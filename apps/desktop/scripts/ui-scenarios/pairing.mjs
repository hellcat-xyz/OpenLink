// End-to-end pairing against the running desktop app, with `openlink-cli` as the phone.
// The QR code is read from the rendered window (as a camera would) and decoded with jsQR; the
// CLI pairs over TLS with ALPN openlink-pair/1, then holds a trusted session that reports device
// info and battery. Nothing here bypasses the engine: every state comes from the Rust backend.
import { spawn } from "node:child_process";
import { writeFileSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import jsQR from "jsqr";

const root = resolve(import.meta.dirname, "../../../..");
const cli = join(root, "target", "debug", "openlink-cli.exe");
const work = join(root, "target", "ui", "e2e");
mkdirSync(work, { recursive: true });
const identity = join(work, "phone-identity.pk8");

function run(args, onLine) {
  return new Promise((resolvePromise, reject) => {
    const child = spawn(cli, args, { cwd: root });
    let out = "";
    child.stdout.on("data", (chunk) => {
      out += chunk;
      for (const line of String(chunk).split(/\r?\n/)) if (line) onLine?.(line);
    });
    child.stderr.on("data", (chunk) => process.stderr.write(chunk));
    child.on("exit", (code) => (code === 0 ? resolvePromise(out) : reject(new Error(`cli ${args[0]} exited ${code}: ${out}`))));
  });
}

async function readQr(page) {
  const pixels = await page.evaluate(async () => {
    const svg = document.querySelector("svg.qr");
    if (!svg) return null;
    const size = 512;
    const data = new XMLSerializer().serializeToString(svg);
    const img = new Image();
    img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(data);
    await img.decode();
    const canvas = document.createElement("canvas");
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext("2d");
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(img, 0, 0, size, size);
    return { size, data: Array.from(ctx.getImageData(0, 0, size, size).data) };
  });
  if (!pixels) throw new Error("no QR code rendered");
  const code = jsQR(Uint8ClampedArray.from(pixels.data), pixels.size, pixels.size);
  if (!code) throw new Error("QR code not decodable");
  return code.data;
}

export default async function scenario({ page, shot, setTheme, key }) {
  const results = [];
  const check = (name, ok, detail = "") => {
    results.push(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` (${detail})` : ""}`);
    if (!ok) throw new Error(`${name} failed ${detail}`);
  };

  await setTheme("dark");
  await key("Control+1");
  await shot("e2e-01-onboarding-dark");
  await setTheme("light");
  await shot("e2e-01-onboarding-light");
  await setTheme("dark");

  await page.getByRole("button", { name: "Pair a device" }).first().click();
  await page.locator("svg.qr").waitFor();
  await shot("e2e-02-pairing-qr-dark");
  await setTheme("light");
  await shot("e2e-02-pairing-qr-light");
  await setTheme("dark");

  const payload = await readQr(page);
  check("QR payload is an OpenLink pairing code", payload.startsWith("openlink:pair?v=1&"));
  const qrFile = join(work, "qr.txt");
  writeFileSync(qrFile, payload);

  let cliSas = null;
  const pairing = run(["pair", "--qr", `@${qrFile}`, "--identity", identity, "--name", "CLI phone"], (line) => {
    if (line.startsWith("sas ")) cliSas = line.slice(4);
  });
  await page.locator(".pairing-sas").waitFor({ timeout: 15000 });
  const pcSas = (await page.locator(".pairing-sas").innerText()).trim();
  await shot("e2e-03-confirm-code-dark");
  for (let i = 0; i < 50 && !cliSas; i++) await page.waitForTimeout(100);
  check("PC and phone show the same code", pcSas === cliSas, `${pcSas} / ${cliSas}`);
  await page.getByRole("button", { name: "Codes match, pair" }).click();
  const paired = await pairing;
  const pcId = paired.match(/paired (\S+)/)?.[1];
  check("phone stored the PC", Boolean(pcId));
  await page.getByText("is paired").waitFor();
  await shot("e2e-04-paired-dark");
  await page.getByRole("button", { name: "Done" }).click();

  const port = Number(new URL(`http://${payload.match(/a=([^&,]+)/)?.[1]}`).port);
  const session = run([
    "phone", "--addr", `127.0.0.1:${port}`, "--pc", pcId, "--identity", identity,
    "--name", "CLI phone", "--battery", "73", "--charging", "--seconds", "120",
  ]);
  await page.locator(".battery-value").waitFor({ timeout: 15000 });
  const battery = (await page.locator(".battery-value").innerText()).replace(/\s/g, "");
  check("battery from the trusted session is shown", battery === "73%", battery);
  await shot("e2e-05-overview-connected-dark");
  await setTheme("light");
  await shot("e2e-05-overview-connected-light");
  await setTheme("dark");

  await key("Control+2");
  await shot("e2e-06-devices-dark");
  await page.getByRole("button", { name: "More actions" }).click();
  await shot("e2e-07-device-menu-dark");
  await page.getByRole("menuitem", { name: "Forget device…" }).click();
  await shot("e2e-08-forget-confirm-dark");
  await page.getByRole("button", { name: "Forget device" }).click();
  const closed = await session;
  check("forgetting closes the phone's session with unpaired", /Unpaired/.test(closed), closed.trim());
  await page.getByText("No paired devices").waitFor();
  await shot("e2e-09-after-forget-dark");

  let refused = false;
  try {
    await run(["phone", "--addr", `127.0.0.1:${port}`, "--pc", pcId, "--identity", identity, "--seconds", "3"]);
  } catch {
    refused = true;
  }
  check("revoked phone cannot reconnect", refused);

  await key("Control+k");
  await page.keyboard.type("pair");
  await shot("e2e-10-palette-pair-dark");
  await page.keyboard.press("Escape");

  writeFileSync(join(work, "results.txt"), results.join("\n") + "\n");
  console.log(results.join("\n"));
}
