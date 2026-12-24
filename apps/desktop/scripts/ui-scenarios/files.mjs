// End-to-end file transfer between the running desktop app and the Android app (adb), through
// the real session and openlink-file/1 data connections. The phone side is FilesEndToEndTest.
// For each size: the phone offers a synthetic file, this script accepts it in the Files page,
// checks the received file's SHA-256 independently (Get-FileHash), then sends it back with the
// native picker (filled by pick-file.ps1 through Win32 messages) and the phone verifies the copy. It records durations,
// CPU time and memory of both processes and the clipboard round trip during a transfer.
// Requires a paired, connected phone. Received files are deleted afterwards.
//   SIZES=1048576,104857600,1073741824 node scripts/ui-check.mjs ../../target/ui/files-e2e files
import { spawn, execFile, execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync, rmSync, existsSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "../../../..");
const adb = join(process.env.LOCALAPPDATA, "Android", "Sdk", "platform-tools", "adb.exe");
const serial = process.env.ANDROID_SERIAL ?? "emulator-5554";
const work = join(root, "target", "ui", "files-e2e");
mkdirSync(work, { recursive: true });
const PKG = "io.github.hellcatxyz.openlink";
const SIZES = (process.env.SIZES ?? "1048576,104857600,1073741824").split(",").map(Number);
const RUN = Date.now().toString(36);

const sh = (...args) => execFileSync(adb, ["-s", serial, "shell", ...args], { encoding: "utf8" });
const ps = (command) => execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", command], { encoding: "utf8" }).trim();
const pcProcess = () => {
  const [cpu, ws, priv] = ps("$p = Get-Process openlink | Select-Object -First 1; '{0} {1} {2}' -f $p.TotalProcessorTime.TotalMilliseconds, $p.WorkingSet64, $p.PrivateMemorySize64").split(" ").map(Number);
  return { cpu, ws, priv };
};
const mib = (n) => (n / 1048576).toFixed(1);

export default async function scenario({ page, shot, setTheme, key }) {
  const results = [];
  const check = (name, ok, detail = "") => {
    results.push(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` (${detail})` : ""}`);
    console.log(results.at(-1));
    writeFileSync(join(work, "results.txt"), results.join("\n") + "\n");
    if (!ok) throw new Error(`${name} failed ${detail}`);
  };
  const note = (line) => {
    results.push(`INFO ${line}`);
    console.log(results.at(-1));
    writeFileSync(join(work, "results.txt"), results.join("\n") + "\n");
  };
  const invoke = (cmd, args) => page.evaluate(([c, a]) => window.__TAURI_INTERNALS__.invoke(c, a), [cmd, args]);

  const model = sh("getprop", "ro.product.model").trim();
  const engine = await invoke("get_engine");
  const device = engine.devices
    .filter((d) => d.platform === "android" && d.info?.model === model)
    .sort((a, b) => b.paired_at_ms - a.paired_at_ms)[0];
  check("the adb device is paired with this PC", Boolean(device), model);
  await invoke("set_device_permissions", { id: device.id, permissions: { ...device.permissions, files_send: true, files_receive: true, clipboard_send: true } });

  const lines = [];
  sh("logcat", "-c");
  const logcat = spawn(adb, ["-s", serial, "logcat", "-s", "OpenLinkE2E:I"]);
  logcat.stdout.on("data", (c) => lines.push(...String(c).split(/\r?\n/)));
  const waitLog = async (re, ms = 120000) => {
    for (let t = 0; t < ms; t += 200) {
      const hit = lines.find((l) => re.test(l));
      if (hit) return hit.match(re);
      await page.waitForTimeout(200);
    }
    throw new Error(`phone did not log ${re}`);
  };
  try { sh("am", "force-stop", PKG); } catch {}
  for (const p of ["android.permission.ACCESS_LOCAL_NETWORK", "android.permission.POST_NOTIFICATIONS"]) {
    try { sh("pm", "grant", PKG, p); } catch {}
  }
  // The activity must resume to start connecting: wake a sleeping emulator or phone screen.
  try { sh("input", "keyevent", "KEYCODE_WAKEUP"); sh("wm", "dismiss-keyguard"); } catch {}
  const instrument = new Promise((done) => {
    const child = spawn(adb, ["-s", serial, "shell", "am", "instrument", "-w", "-r", "-e", "class", `${PKG}.FilesEndToEndTest`, "-e", "e2e", "files", "-e", "run", RUN, "-e", "sizes", SIZES.join(","), `${PKG}.test/androidx.test.runner.AndroidJUnitRunner`]);
    let out = "";
    child.stdout.on("data", (c) => (out += c));
    child.on("exit", () => done(out));
  });

  await page.keyboard.press("Escape");
  await setTheme("dark");
  await key("Control+5");
  await waitLog(/READY/, 180000);
  const files = () => invoke("get_files");
  const downloads = (await files()).download_dir;
  check("download folder is configured", Boolean(downloads), downloads);

  let first = true;
  for (const size of SIZES) {
    // ----- Phone to PC -----
    const [, id, phoneSha] = await waitLog(new RegExp(`OFFERED (\\S+) ${size} ([0-9a-f]{64})`), 300000);
    const offered = await waitFor(async () => (await files()).transfers.find((t) => t.id === id && t.status === "awaiting_decision"));
    check(`${mib(size)} MiB offer is waiting for approval on the PC`, Boolean(offered));
    if (first) {
      await shot("files-01-approval-dark");
    }
    const before = pcProcess();
    await page.locator(`[data-transfer="${id}"]`).getByRole("button", { name: "Accept" }).click();
    let peakWs = before.ws;
    let shotTaken = false;
    const done = await waitFor(async () => {
      const t = (await files()).transfers.find((x) => x.id === id);
      if (t?.status === "running") {
        peakWs = Math.max(peakWs, pcProcess().ws);
        if (first && !shotTaken && t.bytes > 0) {
          shotTaken = true;
          await shot("files-02-receiving-dark");
          await setTheme("light");
          await shot("files-02-receiving-light");
          await setTheme("dark");
        }
      }
      return t && ["completed", "rejected", "stopped"].includes(t.status) ? t : null;
    }, 3600000, 500);
    const after = pcProcess();
    const seconds = (done.finished_ms - (done.created_ms)) / 1000;
    check(`${mib(size)} MiB phone to PC completed`, done.status === "completed", `${done.status} ${done.reason ?? ""}`);
    const path = join(downloads, done.files[0].name);
    check("received file exists under its own name", existsSync(path), path);
    const pcSha = ps(`(Get-FileHash -Algorithm SHA256 -LiteralPath '${path.replace(/'/g, "''")}').Hash`).toLowerCase();
    check(`${mib(size)} MiB phone to PC SHA-256 matches (Get-FileHash)`, pcSha === phoneSha, pcSha);
    const [, , sendMs, sendCpu, sendMem] = await waitLog(new RegExp(`SENT ${id} (\\S+) ${size} (\\d+) (\\d+) (.*)`));
    note(`phone->PC ${mib(size)} MiB: phone-measured ${sendMs} ms (${(size / 1048576 / (sendMs / 1000)).toFixed(1)} MiB/s); offer-to-finish ${seconds.toFixed(1)} s; PC CPU ${(after.cpu - before.cpu).toFixed(0)} ms; PC peak working set ${mib(peakWs)} MiB (before ${mib(before.ws)}); phone CPU ${sendCpu * 10} ms; phone ${sendMem}`);
    if (first) {
      await page.waitForTimeout(400);
      await shot("files-03-completed-dark");
    }

    // ----- PC to phone: the native picker -----
    await waitLog(new RegExp(`AWAIT_PC ${size}`));
    const picked = invoke("pick_files_to_send", { device: device.id });
    // Asynchronous: a synchronous child would block the event loop that carries the request above.
    await new Promise((done, fail) =>
      execFile("powershell.exe", ["-NoProfile", "-NonInteractive", "-File", join(import.meta.dirname, "pick-file.ps1"), "-Path", path], (e) => (e ? fail(e) : done())),
    );
    const outId = await picked;
    check(`${mib(size)} MiB offered to the phone through the native picker`, typeof outId === "string", String(outId));
    const before2 = pcProcess();
    let clipMs = null;
    const done2 = await waitFor(async () => {
      const t = (await files()).transfers.find((x) => x.id === outId);
      if (t?.status === "running" && clipMs === null && t.bytes > t.total * 0.2 && size >= 100 * 1048576) {
        // Control-session responsiveness while the data connection is saturated.
        const startedAt = Date.now();
        const transfer = await invoke("send_clipboard_text", { device: device.id, text: `e2e ${RUN} ${size}`, sensitive: false });
        await waitFor(async () => (await invoke("get_features")).clipboard.find((c) => c.transfer === transfer && c.state !== "sending"), 15000, 20);
        clipMs = Date.now() - startedAt;
      }
      return t && ["completed", "rejected", "stopped"].includes(t.status) ? t : null;
    }, 3600000, 250);
    const after2 = pcProcess();
    check(`${mib(size)} MiB PC to phone completed`, done2.status === "completed", `${done2.status} ${done2.reason ?? ""}`);
    const [, , , got, recvMs, recvCpu, recvMem] = await waitLog(new RegExp(`RECEIVED (\\S+) (\\S+) ${size} (\\S+) (\\d+) (\\d+) (.*)`), 600000);
    check(`${mib(size)} MiB PC to phone SHA-256 matches on the phone`, got === phoneSha, got);
    note(`PC->phone ${mib(size)} MiB: phone-measured ${recvMs} ms (${(size / 1048576 / (recvMs / 1000)).toFixed(1)} MiB/s); PC CPU ${(after2.cpu - before2.cpu).toFixed(0)} ms; phone CPU ${recvCpu * 10} ms; phone ${recvMem}${clipMs !== null ? `; clipboard answered in ${clipMs} ms during the transfer` : ""}`);
    rmSync(path, { force: true });
    first = false;
  }
  await waitLog(/DONE/, 60000);
  const output = await instrument;
  logcat.kill();
  check("instrumented test passed", /OK \(1 test\)/.test(output), output.split("\n").slice(-3).join(" ").trim());
  await invoke("clear_file_transfers");

  async function waitFor(fn, ms = 60000, step = 200) {
    for (let t = 0; t < ms; t += step) {
      const v = await fn();
      if (v) return v;
      await page.waitForTimeout(step);
    }
    throw new Error("timed out");
  }
}
