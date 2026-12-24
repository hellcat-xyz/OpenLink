// End-to-end pairing between the running desktop app and the Android app on a device or
// emulator (adb). The QR text is read from the desktop window and handed to the app's real
// pairing path by the instrumented PairingEndToEndTest; everything after that is production code.
import { spawn } from "node:child_process";
import { writeFileSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import jsQR from "jsqr";

const root = resolve(import.meta.dirname, "../../../..");
const adb = join(process.env.LOCALAPPDATA, "Android", "Sdk", "platform-tools", "adb.exe");
const work = join(root, "target", "ui", "android-e2e");
mkdirSync(work, { recursive: true });

function adbRun(args, onLine) {
  return new Promise((done, fail) => {
    const child = spawn(adb, args);
    let out = "";
    const feed = (chunk) => {
      out += chunk;
      for (const line of String(chunk).split(/\r?\n/)) if (line) onLine?.(line);
    };
    child.stdout.on("data", feed);
    child.stderr.on("data", feed);
    child.on("exit", (code) => (code === 0 ? done(out) : fail(new Error(`adb ${args.join(" ")} exited ${code}: ${out}`))));
  });
}

async function readQr(page) {
  const pixels = await page.evaluate(async () => {
    const svg = document.querySelector("svg.qr");
    if (!svg) return null;
    const img = new Image();
    img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(new XMLSerializer().serializeToString(svg));
    await img.decode();
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 512;
    const ctx = canvas.getContext("2d");
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(img, 0, 0, 512, 512);
    return Array.from(ctx.getImageData(0, 0, 512, 512).data);
  });
  const code = pixels && jsQR(Uint8ClampedArray.from(pixels), 512, 512);
  if (!code) throw new Error("QR code not decodable");
  return code.data;
}

export default async function scenario({ page, shot, setTheme, key }) {
  const results = [];
  const check = (name, ok, detail = "") => {
    results.push(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` (${detail})` : ""}`);
    console.log(results.at(-1));
    if (!ok) throw new Error(`${name} failed ${detail}`);
  };
  await page.keyboard.press("Escape");
  await page.waitForTimeout(300);
  await setTheme("dark");
  await key("Control+1");
  await adbRun(["shell", "pm", "grant", "io.github.hellcatxyz.openlink", "android.permission.ACCESS_LOCAL_NETWORK"]).catch(() => {});
  await adbRun(["shell", "pm", "grant", "io.github.hellcatxyz.openlink", "android.permission.POST_NOTIFICATIONS"]).catch(() => {});
  await adbRun(["logcat", "-c"]);

  await page.getByRole("button", { name: "Add device" }).first().click();
  await page.locator("svg.qr").waitFor();
  const payload = await readQr(page);
  check("QR decoded from the desktop window", payload.startsWith("openlink:pair?v=1&"));

  let phoneSas = null;
  let connected = null;
  const logcat = spawn(adb, ["logcat", "-s", "OpenLinkE2E:I"]);
  logcat.stdout.on("data", (chunk) => {
    for (const line of String(chunk).split(/\r?\n/)) {
      const sas = line.match(/SAS (\d{3} \d{3})/);
      if (sas) phoneSas = sas[1];
      const c = line.match(/CONNECTED (\S+)/);
      if (c) connected = c[1];
    }
  });
  const instrument = adbRun([
    "shell", "am", "instrument", "-w", "-r",
    "-e", "class", "io.github.hellcatxyz.openlink.PairingEndToEndTest",
    "-e", "qr", Buffer.from(payload).toString("base64"),
    "-e", "hold", "20000",
    "io.github.hellcatxyz.openlink.test/androidx.test.runner.AndroidJUnitRunner",
  ]);

  await page.locator(".pairing-sas").waitFor({ timeout: 40000 });
  const pcSas = (await page.locator(".pairing-sas").innerText()).trim();
  for (let i = 0; i < 100 && !phoneSas; i++) await page.waitForTimeout(100);
  check("PC and Android phone show the same code", pcSas === phoneSas, `${pcSas} / ${phoneSas}`);
  await shot("android-e2e-01-confirm");
  await page.getByRole("button", { name: "Codes match, pair" }).click();
  await page.getByText("is paired").waitFor({ timeout: 20000 });
  await page.getByRole("button", { name: "Done" }).click();

  // With several paired phones, look at this one: wait for its session, then select it.
  for (let i = 0; i < 600 && !connected; i++) await page.waitForTimeout(100);
  const model = (await adbRun(["shell", "getprop", "ro.product.model"])).trim();
  await page.locator(".segmented .segment", { hasText: model }).click().catch(() => {});
  await page.locator(".detail-list", { hasText: model }).waitFor({ timeout: 60000 });

  await page.locator(".battery-value").waitFor({ timeout: 60000 });
  const battery = (await page.locator(".battery-value").innerText()).replace(/\s/g, "");
  check("battery from the Android BatteryManager is shown", /^\d{1,3}%$/.test(battery), battery);
  const facts = await page.locator(".detail-list").innerText();
  check("device info from the Android Build API is shown", /Android/.test(facts) && /API \d+/.test(facts), facts.replace(/\s+/g, " "));
  check("phone reported a connected address", Boolean(connected), String(connected));
  await shot("android-e2e-02-overview-dark");
  await setTheme("light");
  await shot("android-e2e-02-overview-light");
  await setTheme("dark");

  const output = await instrument;
  logcat.kill();
  check("instrumented test passed", /OK \(1 test\)/.test(output), output.split("\n").slice(-3).join(" ").trim());
  writeFileSync(join(work, "results.txt"), results.join("\n") + "\n");
}
