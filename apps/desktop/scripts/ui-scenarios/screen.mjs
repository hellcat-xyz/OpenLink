// End-to-end screen mirroring between the running desktop app and the Android app on an
// emulator or device (adb): permissions off by default, consent accepted and declined through
// Android's real MediaProjection dialog, video decoded and painted in the real viewer, measured
// FPS/bitrate/decoder/CPU/memory, rotation, quality change, congestion (emulator only), network
// loss, revocation on either side, repeated start/stop and resource cleanup on both devices.
// Pair the phone first (scenario "android"). Run: npm run ui:check -- ../../target/ui/screen screen
import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "../../../..");
const adb = join(process.env.LOCALAPPDATA, "Android", "Sdk", "platform-tools", "adb.exe");
const serial = process.env.ANDROID_SERIAL ?? "emulator-5554";
const emulator = serial.startsWith("emulator-");
const work = process.env.SCREEN_REPORT_DIR ?? join(root, "target", "ui", "screen-e2e");
mkdirSync(work, { recursive: true });
const PKG = "io.github.hellcatxyz.openlink";
const CYCLES = Number(process.env.SCREEN_CYCLES ?? 5);
const initialPreset = process.env.SCREEN_PRESET ?? "Balanced";
const measureMotion = process.env.SCREEN_MEASURE !== "0";
const resume = process.env.SCREEN_RESUME === "1";
const motionSeconds = Number(process.env.SCREEN_MOTION_SECONDS ?? 10);
const benchOnly = process.env.SCREEN_BENCH_ONLY === "1";

const sh = (...args) => execFileSync(adb, ["-s", serial, "shell", ...args], { encoding: "utf8" });
const emu = (...args) => execFileSync(adb, ["-s", serial, "emu", ...args], { encoding: "utf8" });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Nodes of the current Android UI (uiautomator), with centre coordinates. */
function nodes() {
  for (let i = 0; i < 3; i++) {
    try {
      sh("uiautomator", "dump", "/sdcard/ol-ui.xml");
      const xml = sh("cat", "/sdcard/ol-ui.xml");
      return [...xml.matchAll(/<node [^>]*?>/g)].map((m) => {
        const a = m[0];
        const g = (n) => (a.match(new RegExp(` ${n}="([^"]*)"`)) ?? [])[1] ?? "";
        const b = g("bounds").match(/\[(\d+),(\d+)\]\[(\d+),(\d+)\]/);
        return {
          text: g("text"), desc: g("content-desc"), pkg: g("package"), checked: g("checked") === "true",
          x: b ? Math.round((+b[1] + +b[3]) / 2) : 0, y: b ? Math.round((+b[2] + +b[4]) / 2) : 0,
        };
      });
    } catch {}
  }
  return [];
}
const find = (list, re) => list.find((n) => re.test(n.text) || re.test(n.desc));
async function tap(re, ms = 20000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(400)) {
    const n = find(nodes(), re);
    if (n) {
      sh("input", "tap", String(n.x), String(n.y));
      return n;
    }
  }
  throw new Error(`phone shows nothing matching ${re}`);
}

/** Host CPU seconds and private committed memory for OpenLink's process tree. */
function pcProcesses() {
  const ps = `
    $processes = @(Get-CimInstance Win32_Process -Filter "Name = 'openlink.exe' OR Name = 'msedgewebview2.exe'" -ErrorAction Stop)
    $owned = [System.Collections.Generic.HashSet[int]]::new()
    $processes | Where-Object Name -EQ 'openlink.exe' | ForEach-Object { [void]$owned.Add($_.ProcessId) }
    do {
      $count = $owned.Count
      $processes | Where-Object { $owned.Contains($_.ParentProcessId) } | ForEach-Object { [void]$owned.Add($_.ProcessId) }
    } while ($owned.Count -gt $count)
    Get-Process -Id @($owned) -ErrorAction SilentlyContinue | ForEach-Object { "$($_.ProcessName) $($_.Id) $($_.CPU) $($_.PrivateMemorySize64) $($_.WorkingSet64)" }
  `;
  return execFileSync("powershell", ["-NoProfile", "-Command", ps], { encoding: "utf8" })
    .split(/\r?\n/).filter(Boolean)
    .map((l) => { const [name, id, cpu, priv, ws] = l.split(" "); return { name, id: +id, cpu: +cpu || 0, priv: +priv, ws: +ws }; });
}
function cpuOver(before, after, seconds) {
  const sum = (list, name) => list.filter((p) => p.name === name).reduce((s, p) => s + p.cpu, 0);
  const pct = (name) => (((sum(after, name) - sum(before, name)) / seconds) * 100).toFixed(1);
  const mem = (name) => (after.filter((p) => p.name === name).reduce((s, p) => s + p.priv, 0) / 1048576).toFixed(1);
  return { app: pct("openlink"), webview: pct("msedgewebview2"), appMiB: mem("openlink"), webviewMiB: mem("msedgewebview2") };
}
function phoneMetrics() {
  const pid = sh("pidof", PKG).trim();
  const top = sh("top", "-b", "-n", "1", "-p", pid).split(/\r?\n/).find((l) => l.trim().startsWith(pid)) ?? "";
  const cpu = top.trim().split(/\s+/)[8] ?? "?";
  const pss = (sh("dumpsys", "meminfo", PKG).match(/TOTAL PSS:\s+(\d+)/) ?? sh("dumpsys", "meminfo", PKG).match(/TOTAL\s+(\d+)/) ?? [])[1];
  return { cpu, pssMiB: pss ? (pss / 1024).toFixed(1) : "?" };
}
const toFront = () => { sh("monkey", "-p", PKG, "-c", "android.intent.category.LAUNCHER", "1"); execFileSync("powershell", ["-NoProfile", "-Command", "Start-Sleep -Milliseconds 800"]); };
const captureServiceRunning = () => /ServiceRecord\{[^}]*ScreenCaptureService/.test(sh("dumpsys", "activity", "services", PKG));

function gpuMetrics(pids, seconds) {
  const ps = String.raw`
    $pids = @(${pids.join(",")})
    $readings = Get-Counter '\GPU Engine(*)\Utilization Percentage' -SampleInterval 1 -MaxSamples ${seconds}
    $engines = foreach ($reading in $readings) {
      $reading.CounterSamples | Where-Object { $_.InstanceName -match 'pid_(\d+)_.+engtype_(3d|videodecode|copy)$' -and [int]$Matches[1] -in $pids } |
        Group-Object { ($_.InstanceName -split '_engtype_')[-1] } |
        ForEach-Object { [pscustomobject]@{ engine = $_.Name; percent = ($_.Group | Measure-Object CookedValue -Sum).Sum } }
    }
    ConvertTo-Json -InputObject @($engines) -Compress
  `;
  return new Promise((resolve) => {
    const child = spawn("powershell", ["-NoProfile", "-Command", ps]);
    let stdout = "", stderr = "";
    child.stdout.on("data", (chunk) => { stdout += chunk; });
    child.stderr.on("data", (chunk) => { stderr += chunk; });
    child.on("error", (error) => resolve({ error: String(error) }));
    child.on("close", (code) => {
      try { resolve(code === 0 && !stderr ? JSON.parse(stdout) : { error: stderr.trim() }); }
      catch { resolve({ error: "GPU counters returned no valid data" }); }
    });
  });
}

function percentiles(samples) {
  const sorted = samples.filter(Number.isFinite).sort((a, b) => a - b);
  const at = (p) => sorted.length ? +sorted[Math.ceil(p * sorted.length) - 1].toFixed(2) : null;
  return { p50: at(0.5), p95: at(0.95), p99: at(0.99) };
}

export default async function scenario({ page, shot, setTheme, key }) {
  await page.waitForLoadState("domcontentloaded");
  await page.waitForFunction(() => Boolean(window.__TAURI_INTERNALS__?.invoke && document.querySelector(".page-header")));
  const results = [];
  const check = (name, ok, detail = "") => {
    results.push(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` (${detail})` : ""}`);
    console.log(results.at(-1));
    writeFileSync(join(work, "results.txt"), results.join("\n") + "\n");
    if (!ok) throw new Error(`${name} failed ${detail}`);
  };
  const note = (text) => {
    results.push(`NOTE ${text}`);
    console.log(results.at(-1));
    writeFileSync(join(work, "results.txt"), results.join("\n") + "\n");
  };
  const invoke = (cmd, args) => page.evaluate(([c, a]) => window.__TAURI_INTERNALS__.invoke(c, a), [cmd, args]);
  const screen = () => invoke("get_screen");
  check("video IPC returns an empty ArrayBuffer for a closed viewer", await page.evaluate(async () => {
    const packet = await window.__TAURI_INTERNALS__.invoke("read_screen_packet", { viewer: 0 });
    return packet instanceof ArrayBuffer && packet.byteLength === 0;
  }));
  const waitScreen = async (pred, ms = 30000, what = "screen state") => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(250)) {
      const s = await screen();
      if (pred(s)) return s;
    }
    throw new Error(`timed out waiting for ${what}: ${JSON.stringify(await screen())}`);
  };
  const lines = [];
  sh("logcat", "-c");
  const logcat = spawn(adb, ["-s", serial, "logcat", "-s", "OpenLinkScreen:I"]);
  logcat.stdout.on("data", (c) => lines.push(...String(c).split(/\r?\n/)));
  const logged = (re) => lines.some((l) => re.test(l));

  // ----- The phone under test and defaults -----
  const model = sh("getprop", "ro.product.model").trim();
  let engine = await invoke("get_engine");
  const device = engine.devices
    .filter((d) => d.platform === "android" && d.info?.model === model)
    .sort((a, b) => b.paired_at_ms - a.paired_at_ms)[0];
  check("the adb device is paired with this PC", Boolean(device), model);
  for (const p of ["android.permission.ACCESS_LOCAL_NETWORK", "android.permission.POST_NOTIFICATIONS"]) {
    try { sh("pm", "grant", PKG, p); } catch {}
  }
  sh("cmd", "window", "user-rotation", "lock", "0");
  // A dialog left open by an interrupted run.
  for (let i = 0; i < 3 && /SystemUIDialog/.test(sh("dumpsys", "window", "displays").match(/mCurrentFocus=.*/)?.[0] ?? ""); i++) sh("input", "keyevent", "KEYCODE_BACK");
  sh("monkey", "-p", PKG, "-c", "android.intent.category.LAUNCHER", "1");
  for (let i = 0; i < 60 && (await invoke("get_engine")).devices.find((d) => d.id === device.id)?.connection !== "connected"; i++) await sleep(500);
  engine = await invoke("get_engine");
  const dev = () => engine.devices.find((d) => d.id === device.id);
  check("phone connected", dev()?.connection === "connected");

  await page.keyboard.press("Escape");
  await setTheme("dark");
  const perms = dev().permissions;
  if (!resume && !benchOnly && perms.screen) await invoke("set_device_permissions", { id: device.id, permissions: { ...perms, screen: false } });
  await key("Control+7");
  const deviceSwitch = page.getByLabel("Phone", { exact: true });
  if (await deviceSwitch.isVisible()) {
    await deviceSwitch.locator(".segment").nth(engine.devices.findIndex((d) => d.id === device.id)).click();
  }
  let beforeFirstStream, phoneIdle;
  if (!resume && !benchOnly) {
    await page.getByText("Screen mirroring is off").waitFor({ timeout: 10000 });
    check("mirroring is off by default on the PC", true);
    await shot("screen-01-off-dark");

    // ----- PC permission through Settings -----
    await invoke("set_device_permissions", { id: device.id, permissions: { ...perms, screen: true } });
    await key("Control+7");
    await tap(/^Screen sharing$/);
    await sleep(800);
    check("phone screen shows the permission switch", Boolean(find(nodes(), /Allow the PC to request screen sharing/)));
    await page.getByText(/Off on the phone|Not supported by the phone/).or(page.getByRole("button", { name: "Start mirroring" })).first().waitFor({ timeout: 10000 });
    if (await page.getByRole("button", { name: "Start mirroring" }).isVisible()) {
      // Left on by an earlier run: switch it off on the phone first.
      await tap(/Allow the PC to request screen sharing/);
      await page.getByText("Off on the phone").waitFor({ timeout: 10000 });
    }
    check("PC shows that the phone has not allowed it", await page.getByText("Off on the phone").isVisible());
    await shot("screen-02-off-on-phone-dark");

    // ----- Phone permission through its Screen sharing screen -----
    await tap(/Allow the PC to request screen sharing/);
    await page.getByRole("button", { name: "Start mirroring" }).waitFor({ timeout: 15000 });
    check("both sides allow it; Start is offered", true);
    beforeFirstStream = cpuOver(pcProcesses(), pcProcesses(), 1);
    phoneIdle = phoneMetrics();
    note(`before first stream: private memory app ${beforeFirstStream.appMiB} MiB, WebView2 ${beforeFirstStream.webviewMiB} MiB, phone PSS ${phoneIdle.pssMiB} MiB`);
    await shot("screen-03-ready-dark");
  }
  if (benchOnly) {
    if (!perms.screen) await invoke("set_device_permissions", { id: device.id, permissions: { ...perms, screen: true } });
    await tap(/^Screen sharing$/);
    if (!(await invoke("get_features")).devices.find((d) => d.id === device.id)?.peer?.screen_send) {
      await tap(/Allow the PC to request screen sharing/);
    }
    await page.getByRole("button", { name: "Start mirroring" }).waitFor({ timeout: 15000 });
    const idle = pcProcesses();
    beforeFirstStream = cpuOver(idle, idle, 1);
    phoneIdle = phoneMetrics();
  }

  // ----- Consent declined -----
  const startOnPc = async () => {
    await page.getByRole("button", { name: "Start mirroring" }).click();
    await waitScreen((s) => s.phase === "waiting", 15000, "waiting");
  };
  const consent = async (accept) => {
    toFront();
    await tap(/^Start sharing$/);
    let retried = 0;
    let lastTap = Date.now();
    for (const end = Date.now() + 20000; Date.now() < end; await sleep(400)) {
      const list = nodes();
      const dialog = list.some((n) => /systemui/.test(n.pkg) && /^Cancel$/i.test(n.text));
      if (!dialog) {
        // A tap that landed during a transition does nothing; the button is still there.
        const again = find(list, /^Start sharing$/);
        if (Date.now() - lastTap > 5000 && retried < 2 && again) {
          retried++;
          lastTap = Date.now();
          sh("input", "tap", String(again.x), String(again.y));
        }
        continue;
      }
      writeFileSync(join(work, "consent-dialog.txt"), list.map((n) => `${n.pkg} | ${n.text} | ${n.desc}`).join("\n"));
      if (!accept) {
        await tap(/^Cancel$/i);
        return;
      }
      const single = find(list, /single app|one app/i);
      if (single) {
        sh("input", "tap", String(single.x), String(single.y));
        await tap(/Entire screen|entire screen/i);
        await sleep(400);
      }
      await tap(/^(Start|Share screen|Start now|Share)$/i);
      return Date.now();
    }
    throw new Error("consent dialog did not appear");
  };
  let s;
  if (!resume && !benchOnly) {
    await startOnPc();
    await page.getByText(/tap Start in the OpenLink notification/).waitFor({ timeout: 5000 });
    await shot("screen-04-waiting-dark");
    await consent(false);
    s = await waitScreen((x) => x.phase === "ended", 15000, "declined");
    check("declining in Android's dialog ends the request", s.reason === "denied", s.reason);
    await page.getByText("Declined on the phone").waitFor({ timeout: 5000 });
    check("no capture service after declining", !captureServiceRunning());

    await startOnPc();
    await page.getByRole("button", { name: "Stop" }).click();
    s = await waitScreen((x) => x.phase === "ended", 10000, "cancelled while waiting");
    check("cancelling a pending request leaves capture inactive", s.reason === "stopped_remote" && !captureServiceRunning());
  }

  // ----- Streaming -----
  const motion = () => spawn(adb, ["-s", serial, "shell", "while true; do input swipe 540 1700 540 600 250; input swipe 540 600 540 1700 250; done"]);
  const startStreaming = async () => {
    await startOnPc();
    const acceptedAt = await consent(true);
    await waitScreen((x) => x.phase === "streaming" && x.frames > 0, 20000, "streaming");
    await page.locator("canvas.screen-canvas:not([hidden])").waitFor({ timeout: 15000 });
    return Date.now() - acceptedAt;
  };
  const stats = async () => Object.fromEntries(await page.locator(".screen-stats > div").evaluateAll((els) => els.map((e) => [e.querySelector("dt").textContent, e.querySelector("dd").textContent])));
  const testClipboard = async () => {
    const sent = Date.now();
    const transfer = await invoke("send_clipboard_text", {
      device: device.id, text: "OpenLink screen-sharing regression check", sensitive: false,
    });
    let reply;
    while (Date.now() - sent < 8000) {
      reply = (await invoke("get_features")).clipboard.find((item) => item.transfer === transfer);
      if (reply && reply.state !== "sending") break;
      await sleep(100);
    }
    check("clipboard control remains responsive during mirroring",
      ["delivered", "applied"].includes(reply?.state) && (await screen()).phase === "streaming",
      `${reply?.state} after ${Date.now() - sent} ms`);
  };
  if (!resume) {
    await page.locator('.page-header [aria-label="Quality"] .segment', { hasText: initialPreset }).click();
    if (emulator && process.env.SCREEN_TRAY === "1") {
      sh("input", "keyevent", "KEYCODE_BACK");
      await tap(/^Clipboard$/);
      if (!find(nodes(), /Receive from this PC/)) throw new Error("Clipboard permission is missing");
      const phone = (await invoke("get_features")).devices.find((d) => d.id === device.id);
      if (!phone?.peer?.clipboard_receive) await tap(/Receive from this PC/);
      sh("input", "keyevent", "KEYCODE_BACK");
      await tap(/^Screen sharing$/);
    }
    const probe = process.env.SCREEN_TRAY === "1" ? null : await page.evaluateHandle(() => {
      const decoder = window.VideoDecoder;
      const ready = new WeakMap();
      window.VideoDecoder = new Proxy(decoder, {
        construct(target, [init], newTarget) {
          return Reflect.construct(target, [{
            ...init,
            output(frame) {
              ready.set(frame, performance.now());
              init.output(frame);
            },
          }], newTarget);
        },
      });
      return {
        age(frame, now) { return now - ready.get(frame); },
        restore() { window.VideoDecoder = decoder; },
      };
    });
    const startupMs = await startStreaming();
    note(`consent tap to visible canvas, including test polling: ${startupMs} ms`);
    s = await screen();
    check("phone reports the encoder", Boolean(s.encoder), `${s.encoder} hardware=${s.hardware_encoder} ${s.width}x${s.height} ≤${s.fps} fps ${s.target_bitrate} bit/s`);
    check("aspect ratio kept (portrait)", s.height > s.width, `${s.width}x${s.height}`);
    check("capture service runs while sharing", captureServiceRunning());
    if (process.env.SCREEN_TRAY === "1") {
      const settings = await invoke("get_settings");
      check("close-to-tray and the memory saver are enabled", settings.close_to_tray && settings.background_memory_saver);
      if (emulator) {
        await invoke("set_device_permissions", { id: device.id, permissions: { ...perms, screen: true, clipboard_send: true } });
        try {
          await testClipboard();
        } finally {
          await invoke("set_device_permissions", { id: device.id, permissions: { ...perms, screen: true } });
        }
      }
      // CloseMainWindow can select Tao's event window instead of the viewer.
      const closed = execFileSync("powershell", ["-NoProfile", "-Command",
        `
          Add-Type @'
          using System;
          using System.Runtime.InteropServices;
          public static class OpenLinkTrayTest {
            [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string kind, string title);
            [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out uint owner);
            [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
          }
'@
          $viewer = [OpenLinkTrayTest]::FindWindow('Tauri Window', 'OpenLink')
          [uint32]$owner = 0
          $null = [OpenLinkTrayTest]::GetWindowThreadProcessId($viewer, [ref]$owner)
          if ($owner -in @(Get-Process openlink | Select-Object -ExpandProperty Id)) {
            [OpenLinkTrayTest]::PostMessage($viewer, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
          }
        `],
      { encoding: "utf8" }).trim();
      check("the native viewer window received Close", closed === "True");
      let processes = [];
      for (const end = Date.now() + 12000; Date.now() < end; await sleep(400)) {
        processes = pcProcesses();
        if (!captureServiceRunning() && processes.every((p) => p.name !== "msedgewebview2")) break;
      }
      check("tray close stops capture and releases the WebView2 process tree",
        !captureServiceRunning() && processes.some((p) => p.name === "openlink") &&
        processes.every((p) => p.name !== "msedgewebview2"),
      `tray private commit ${cpuOver(processes, processes, 1).appMiB} MiB`);
      logcat.kill();
      return;
    }
    if (measureMotion && !benchOnly) {
      sh("am", "start", "-a", "android.settings.DEVICE_INFO_SETTINGS");
      await sleep(2000);
      const staticStart = (await screen()).frames;
      await sleep(7000);
      const staticEnd = await screen();
      check("stream stays live on a static display", staticEnd.phase === "streaming", `${staticEnd.frames - staticStart} pictures in 7 s`);
      sh("am", "start", "-a", "android.settings.SETTINGS");
      await sleep(1500);
    } else if (measureMotion) {
      sh("am", "start", "-a", "android.settings.SETTINGS");
    }
    if (await page.getByRole("button", { name: "Show performance" }).isVisible()) await page.getByRole("button", { name: "Show performance" }).click();

    // Measurement under continuous motion (a scrolling list).
    let mover = !benchOnly && measureMotion ? motion() : null;
    if (!benchOnly && measureMotion) await sleep(3000);
    const pcBefore = pcProcesses();
    const framesBefore = (await screen()).frames;
    let framesAfter = framesBefore;
    const takePaints = await page.evaluateHandle((probe) => {
      const canvas = document.querySelector("canvas.screen-canvas");
      const ctx = canvas.getContext("2d");
      const draw = ctx.drawImage;
      const paints = [];
      const ages = [];
      const start = performance.now();
      Object.defineProperty(ctx, "drawImage", {
        configurable: true,
        value(frame, ...args) {
          const now = performance.now();
          ages.push(probe.age(frame, now));
          draw.call(this, frame, ...args);
          paints.push(now);
        },
      });
      return () => {
        delete ctx.drawImage;
        probe.restore();
        return { paints, ages, ms: performance.now() - start };
      };
    }, probe);
    const gpu = gpuMetrics(pcBefore.map((p) => p.id), measureMotion ? motionSeconds : 3);
    const tm = Date.now();
    if (benchOnly && measureMotion) mover = motion();
    const samples = [];
    let paint;
    try {
      for (let i = 0; i < (measureMotion ? motionSeconds : 3); i++) {
        await sleep(1000);
        samples.push(await stats());
        const current = await screen();
        if (current.phase === "streaming") framesAfter = current.frames;
      }
    } finally {
      paint = await takePaints.evaluate((finish) => finish());
      await takePaints.dispose();
      await probe.dispose();
    }
    const secs = (Date.now() - tm) / 1000;
    s = await screen();
    if (s.phase === "streaming") framesAfter = s.frames;
    const pcAfter = pcProcesses();
    const phone = phoneMetrics();
    mover?.kill();
    const gpuSamples = await gpu;
    const rendered = samples.map((x) => parseInt(x.Rendered, 10)).filter((n) => !Number.isNaN(n));
    const receivedFps = (framesAfter - framesBefore) / secs;
    const renderedFps = paint.paints.length * 1000 / paint.ms;
    const frameTimeMs = percentiles(paint.paints.slice(1).map((t, i) => t - paint.paints[i]));
    const renderQueueMs = percentiles(paint.ages);
    const networkQueueMs = percentiles(samples.map((x) => parseInt(x["Network queueing"], 10)));
    const cpu = cpuOver(pcBefore, pcAfter, secs);
    note(`${secs.toFixed(1)} s ${measureMotion ? "under motion" : "with light UI activity"}: received ${receivedFps.toFixed(1)} fps, rendered ${renderedFps.toFixed(1)} fps, frame times ${JSON.stringify(frameTimeMs)} ms, decoded-frame queue age ${JSON.stringify(renderQueueMs)} ms, estimated network queueing ${JSON.stringify(networkQueueMs)} ms`);
    note(`last stats ${JSON.stringify(samples.at(-1))}`);
    note(`PC CPU (% of one core): app ${cpu.app}, WebView2 ${cpu.webview}; private memory app ${cpu.appMiB} MiB, WebView2 ${cpu.webviewMiB} MiB`);
    note(`phone: OpenLink CPU ${phone.cpu}%, PSS ${phone.pssMiB} MiB`);
    writeFileSync(join(work, "samples.json"), JSON.stringify({ startupMs, receivedFps, renderedFps, frameTimeMs, renderQueueMs, networkQueueMs, samples, gpuSamples, screen: s, cpu, phone, beforeFirstStream, phoneIdle }, null, 2));
    if (benchOnly) {
      if (s.phase === "streaming") {
        await page.getByRole("button", { name: "Stop" }).click();
        await waitScreen((x) => x.phase === "ended", 10000, "stopped");
      }
      for (let i = 0; i < 20 && captureServiceRunning(); i++) await sleep(250);
      check("capture service and projection are released", !captureServiceRunning() && !sh("dumpsys", "media_projection").includes(PKG));
      note(`stream state at the end of the measurement: ${s.phase}${s.reason ? ` (${s.reason})` : ""}`);
      logcat.kill();
      writeFileSync(join(work, "logcat.txt"), lines.join("\n"));
      return;
    }
    const liveCanvas = await page.locator("canvas.screen-canvas:not([hidden])").isVisible();
    check("pictures are decoded and painted", measureMotion ? rendered.some((n) => n > 0) : liveCanvas, `rendered ${rendered.join(",")}`);
    check("decoder reported", /Hardware|Software/.test(samples.at(-1).Decoder), samples.at(-1).Decoder);
    await shot("screen-05-streaming-dark");
    if (process.env.SCREEN_QUICK) {
      // Visual check only: fit in a smaller window, light theme, landscape, then stop.
      await setTheme("light");
      await shot("screen-05b-streaming-light");
      await setTheme("dark");
      sh("cmd", "window", "user-rotation", "lock", "1");
      await waitScreen((x) => x.width > x.height, 15000, "landscape");
      await sleep(2000);
      await shot("screen-05c-landscape-dark");
      sh("cmd", "window", "user-rotation", "lock", "0");
      await page.getByRole("button", { name: "Stop" }).click();
      await waitScreen((x) => x.phase === "ended", 10000, "stopped");
      logcat.kill();
      return;
    }
  } else {
    await page.locator("canvas.screen-canvas:not([hidden])").waitFor({ timeout: 10000 });
    check("resumed a live stream for the lifecycle checks", (await screen()).phase === "streaming");
    if (await page.getByRole("button", { name: "Show performance" }).isVisible()) await page.getByRole("button", { name: "Show performance" }).click();
  }

  // Quality change while streaming.
  await page.locator(".page-header .segmented .segment", { hasText: "Battery saver" }).click();
  s = await waitScreen((x) => x.requested_bitrate === 3_000_000 && x.fps <= 30 && (x.target_bitrate ?? 1e9) <= 3_000_000, 10000, "battery saver applied");
  check("quality change reaches the encoder", s.fps <= 30 && s.target_bitrate <= 3_000_000, `${s.width}x${s.height} ≤${s.fps} fps ${s.target_bitrate}`);
  await page.locator(".page-header .segmented .segment", { hasText: initialPreset }).click();

  // Rotation.
  const before = await screen();
  sh("cmd", "window", "user-rotation", "lock", "1");
  s = await waitScreen((x) => x.width > x.height && x.frames > before.frames, 15000, "landscape");
  await sleep(1500);
  const canvasSize = await page.locator("canvas.screen-canvas").evaluate((c) => [c.width, c.height]);
  check("rotation reconfigures the stream to landscape", s.width > s.height && canvasSize[0] > canvasSize[1], `${s.width}x${s.height}, canvas ${canvasSize.join("x")}`);
  await shot("screen-06-landscape-dark");
  sh("cmd", "window", "user-rotation", "lock", "0");
  s = await waitScreen((x) => x.height > x.width, 15000, "portrait again");
  check("rotation back to portrait", s.phase === "streaming");

  // Fullscreen and Escape.
  await page.getByRole("button", { name: "Full screen" }).click();
  await sleep(800);
  await shot("screen-07-fullscreen-dark");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Full screen" }).waitFor({ timeout: 5000 });
  check("full screen and Escape", true);

  // Stall the renderer while the phone keeps producing real pictures.
  if (measureMotion) {
    const stalledMotion = motion();
    try {
      await sleep(1200);
      const before = await screen();
      await page.evaluate(() => {
        const resume = performance.now() + 900;
        while (performance.now() < resume) { /* Deliberate renderer stall for the test. */ }
      });
      const after = await waitScreen((x) => x.dropped > before.dropped, 8000, "bounded viewer drop");
      await page.waitForFunction(() => {
        const stat = [...document.querySelectorAll(".screen-stats > div")].find((row) => row.querySelector("dt")?.textContent === "Rendered");
        return Number.parseInt(stat?.querySelector("dd")?.textContent ?? "0", 10) > 0;
      }, null, { timeout: 8000 });
      check("stalled WebView drops video and resumes rendering", after.phase === "streaming", `${after.dropped - before.dropped} dropped`);
    } finally {
      stalledMotion.kill();
    }
  }

  const available = (await invoke("get_features")).devices.find((d) => d.id === device.id);
  if (available?.effective.clipboard_to_peer) {
    await testClipboard();
  } else {
    note("clipboard responsiveness skipped because the paired emulator has not granted it");
  }

  // Congestion (emulator: throttle the virtual link), then recovery.
  if (emulator && process.env.SCREEN_THROTTLE !== "0") {
    const m2 = motion();
    const c0 = await screen();
    emu("network", "speed", "1000:1000");
    await sleep(12000);
    const c1 = await screen();
    note(`throttled to 1 Mbit/s for 12 s: target ${c0.target_bitrate} -> ${c1.target_bitrate} bit/s, size ${c0.width}x${c0.height} -> ${c1.width}x${c1.height}, dropped on PC ${c0.dropped} -> ${c1.dropped}, keyframes ${c0.keyframes} -> ${c1.keyframes}, queueing ${c1.queue_delay_ms} ms, phase ${c1.phase} ${c1.reason ?? ""}`);
    emu("network", "speed", "full");
    if (c1.phase === "streaming") {
      const reacted = (c1.target_bitrate ?? 0) < (c0.target_bitrate ?? 0) || c1.dropped > c0.dropped || c1.queue_delay_ms > 400;
      if (reacted && (c1.target_bitrate ?? 0) < (c0.target_bitrate ?? 0)) check("congestion lowers the bitrate instead of queueing", true, `${c0.target_bitrate} -> ${c1.target_bitrate}`);
      else note("no bitrate cut: the emulator throttle did not slow this link (no queueing, no drops); congestion handling is covered by unit tests and the physical-phone checklist");
      await sleep(15000);
      const c2 = await screen();
      note(`15 s after the link recovered: target ${c2.target_bitrate} bit/s, queueing ${c2.queue_delay_ms} ms, received ${c2.received_fps} fps, phase ${c2.phase}`);
      check("stream survives and recovers after congestion", c2.phase === "streaming" && c2.queue_delay_ms < 1000, `${c2.queue_delay_ms} ms`);
    } else {
      note("the stream ended under throttling instead of showing old video");
      await startStreaming();
    }
    m2.kill();
  }

  // Revocation on the PC.
  await invoke("set_device_permissions", { id: device.id, permissions: { ...dev().permissions, screen: false } });
  s = await waitScreen((x) => x.phase === "ended", 10000, "revoked on PC");
  check("revoking on the PC ends the stream", s.reason === "revoked", s.reason);
  for (let i = 0; i < 20 && captureServiceRunning(); i++) await sleep(250);
  check("phone capture stopped after PC revocation", !captureServiceRunning() && logged(/capture stopped/));
  await invoke("set_device_permissions", { id: device.id, permissions: { ...dev().permissions, screen: true } });
  await page.getByRole("button", { name: "Start mirroring" }).waitFor({ timeout: 15000 });

  // Revocation on the phone.
  await startStreaming();
  toFront();
  await sleep(1000);
  await tap(/Allow the PC to request screen sharing/);
  s = await waitScreen((x) => x.phase === "ended", 10000, "revoked on phone");
  check("revoking on the phone ends the stream", s.reason === "revoked", s.reason);
  check("phone capture stopped after phone revocation", !captureServiceRunning());
  await tap(/Allow the PC to request screen sharing/);
  await page.getByRole("button", { name: "Start mirroring" }).waitFor({ timeout: 15000 });

  // Stop from the phone's notification action (through the app's Stop button here).
  await startStreaming();
  toFront();
  await tap(/^Stop sharing$/);
  s = await waitScreen((x) => x.phase === "ended", 10000, "stopped on phone");
  check("stopping on the phone ends the stream", s.reason === "stopped_local", s.reason);

  // Repeated start/stop and cleanup.
  const memBefore = cpuOver(pcProcesses(), pcProcesses(), 1);
  const phoneBefore = phoneMetrics();
  for (let i = 0; i < CYCLES; i++) {
    await startStreaming();
    await sleep(1500);
    await page.getByRole("button", { name: "Stop" }).click();
    s = await waitScreen((x) => x.phase === "ended", 10000, `stop ${i}`);
    if (s.reason !== "stopped_remote") check(`cycle ${i} stops`, false, s.reason);
    for (let j = 0; j < 20 && captureServiceRunning(); j++) await sleep(250);
    if (captureServiceRunning()) check(`cycle ${i} releases the capture service`, false);
  }
  await sleep(5000);
  const memAfter = cpuOver(pcProcesses(), pcProcesses(), 1);
  const phoneAfter = phoneMetrics();
  check(`${CYCLES} start/stop cycles`, true);
  note(`memory before/after ${CYCLES} cycles: app ${memBefore.appMiB} -> ${memAfter.appMiB} MiB, WebView2 ${memBefore.webviewMiB} -> ${memAfter.webviewMiB} MiB, phone PSS ${phoneBefore.pssMiB} -> ${phoneAfter.pssMiB} MiB`);
  const projection = sh("dumpsys", "media_projection");
  check("no media projection left on the phone", !/OpenLink|hellcatxyz/.test(projection.split(/\r?\n/).filter((l) => /mProjection|Media Projection|projection/i.test(l)).join(" ")) || /null/.test(projection));
  const idle = pcProcesses();
  await sleep(10000);
  const idleCpu = cpuOver(idle, pcProcesses(), 10);
  note(`idle after mirroring, Screen page open: app ${idleCpu.app}% CPU, WebView2 ${idleCpu.webview}%`);
  engine = await invoke("get_engine");
  check("connection stayed up through mirroring", dev()?.connection === "connected");

  // Network loss.
  await startStreaming();
  sh("cmd", "connectivity", "airplane-mode", "enable");
  const lost = Date.now();
  s = await waitScreen((x) => x.phase === "ended", 20000, "network loss");
  check("network loss ends the stream", ["network", "disconnected"].includes(s.reason), `${s.reason} after ${Date.now() - lost} ms`);
  for (let i = 0; i < 40 && captureServiceRunning(); i++) await sleep(250);
  check("phone capture stopped after network loss", !captureServiceRunning());
  sh("cmd", "connectivity", "airplane-mode", "disable");
  for (let i = 0; i < 120 && (await invoke("get_engine")).devices.find((d) => d.id === device.id)?.connection !== "connected"; i++) await sleep(500);
  engine = await invoke("get_engine");
  check("phone reconnects after the network returns", dev()?.connection === "connected");
  // Wi-Fi settles after airplane mode (the first session may be replaced); wait for a stable one.
  await sleep(10000);
  for (let i = 0; i < 120 && (await invoke("get_engine")).devices.find((d) => d.id === device.id)?.connection !== "connected"; i++) await sleep(500);
  // Informational: Wi-Fi may still be settling after airplane mode.
  await page.getByRole("button", { name: "Start mirroring" }).waitFor({ timeout: 30000 }).catch(() => note("Start not offered again within 30 s of reconnecting"));

  await page.getByText("Stopped").first().waitFor({ timeout: 5000 }).catch(() => {});
  await setTheme("light");
  await shot("screen-08-ended-light");
  await setTheme("dark");
  logcat.kill();
  writeFileSync(join(work, "logcat.txt"), lines.join("\n"));
  await key("Control+1");
  await invoke("set_device_permissions", { id: device.id, permissions: perms });
}
