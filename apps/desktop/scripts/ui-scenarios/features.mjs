// End-to-end notification mirroring and clipboard sharing between the running desktop app and
// the Android app on an emulator or phone (adb), over the real trusted TLS session. The phone side
// is FeaturesEndToEndTest; this script drives the desktop through its UI and posts notifications
// with `adb shell cmd notification` (as com.android.shell). It writes synthetic text to this PC's
// clipboard. Requires a paired, connected phone.
import { spawn, execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "../../../..");
const adb = join(process.env.LOCALAPPDATA, "Android", "Sdk", "platform-tools", "adb.exe");
const serial = process.env.ANDROID_SERIAL ?? "emulator-5554";
const work = join(root, "target", "ui", "features-e2e");
mkdirSync(work, { recursive: true });
const PKG = "io.github.hellcatxyz.openlink";
const PHONE_TEXT = "Von Android: Grüße 👋\nZeile 2\tmit Tab";
const PC_TEXT = "From Windows: 你好 🌍\n\tindented line  ";
const AUTO_TEXT = "auto-sync check ✓ 42";
// Unique tags per run: a removed (snoozed) key stays hidden if it is posted again.
const RUN = Date.now().toString(36);
const [T1, T2, T3] = [`a${RUN}`, `b${RUN}`, `c${RUN}`];

const sh = (...args) => execFileSync(adb, ["-s", serial, "shell", ...args], { encoding: "utf8" });
/** Removes a notification on the phone (snoozing removes it like a swipe, through the system). */
const removeOnPhone = (tag) => {
  const key = sh("cmd", "notification", "list").split(/\r?\n/).find((k) => k.includes(`|${tag}|`));
  if (key) sh("cmd", "notification", "snooze", "--for", "600000", `'${key.trim()}'`);
};
const psOnce = (command) => execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", command], { encoding: "utf8" });
/** The clipboard can be held open briefly by another program (CLIPBRD_E_CANT_OPEN): retry. */
const ps = (command) => {
  for (let attempt = 1; ; attempt++) {
    try {
      return psOnce(command);
    } catch (e) {
      if (attempt >= 10) throw e;
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 300);
    }
  }
};

/** Writes text to the Windows clipboard as another program would (a user copy). */
function windowsCopy(text) {
  const b64 = Buffer.from(text, "utf8").toString("base64");
  ps(`Set-Clipboard -Value ([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('${b64}')))`);
}
function windowsClipboard() {
  return ps("[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-Clipboard -Raw").replace(/\r\n/g, "\n").replace(/\n$/, "");
}

export default async function scenario({ page, shot, setTheme, key }) {
  const results = [];
  const check = (name, ok, detail = "") => {
    results.push(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` (${detail})` : ""}`);
    console.log(results.at(-1));
    writeFileSync(join(work, "results.txt"), results.join("\n") + "\n");
    if (!ok) throw new Error(`${name} failed ${detail}`);
  };
  const invoke = (cmd, args) => page.evaluate(([c, a]) => window.__TAURI_INTERNALS__.invoke(c, a), [cmd, args]);

  // The phone under test: the paired device whose model matches the adb device.
  const model = sh("getprop", "ro.product.model").trim();
  const engine = await invoke("get_engine");
  const device = engine.devices
    .filter((d) => d.platform === "android" && d.info?.model === model)
    .sort((a, b) => b.paired_at_ms - a.paired_at_ms)[0];
  check("the adb device is paired with this PC", Boolean(device), `${model} ${device?.display_name ?? ""}`);
  const name = device.display_name;
  // Pages add the start of the ID when two phones share a name (deviceLabel in DeviceSwitcher.tsx).
  const label = engine.devices.some((d) => d.id !== device.id && d.display_name === name)
    ? `${name} (${device.id.slice(0, 8)})`
    : name;
  /** Selects the phone under test in the page's device switcher (shown with several phones). */
  const selectDevice = async () => {
    const segment = page.locator(".page-header .segmented .segment", { hasText: label });
    if ((await segment.count()) === 0) return;
    await segment.click();
    await page.locator(".page-header .segmented .segment[data-state=on]", { hasText: label }).waitFor({ timeout: 5000 });
  };

  // Logcat markers from the phone side.
  const lines = [];
  sh("logcat", "-c");
  const logcat = spawn(adb, ["-s", serial, "logcat", "-s", "OpenLinkE2E:I"]);
  logcat.stdout.on("data", (c) => lines.push(...String(c).split(/\r?\n/)));
  const waitLog = async (re, ms = 60000) => {
    for (let t = 0; t < ms; t += 200) {
      const hit = lines.find((l) => re.test(l));
      if (hit) return hit;
      await page.waitForTimeout(200);
    }
    throw new Error(`phone did not log ${re}`);
  };

  await page.keyboard.press("Escape");
  await setTheme("dark");
  // A run that failed earlier may have left its instrumentation running.
  try { sh("am", "force-stop", PKG); } catch {}
  for (const p of ["android.permission.ACCESS_LOCAL_NETWORK", "android.permission.POST_NOTIFICATIONS"]) {
    try { sh("pm", "grant", PKG, p); } catch {}
  }
  // Test utility only: on a user's phone, notification access is granted in Settings by hand.
  sh("cmd", "notification", "allow_listener", `${PKG}/${PKG}.notifications.OpenLinkNotificationListener`);
  // Notifications left by earlier runs (all from com.android.shell) are removed first.
  for (const key of sh("cmd", "notification", "list").split(/\r?\n/).filter((k) => k.includes("|com.android.shell|"))) {
    try { sh("cmd", "notification", "snooze", "--for", "600000", `'${key.trim()}'`); } catch {}
  }

  // ----- Defaults: nothing allowed on the PC -----
  await key("Control+3");
  await selectDevice();
  await page.getByText("Notification mirroring is off").waitFor({ timeout: 10000 });
  check("mirroring is off by default on the PC", device.permissions.notifications === false && device.permissions.clipboard_send === false);
  await shot("features-01-notifications-off-dark");

  // ----- PC permissions through Settings -----
  await key("Control+,");
  await page.locator(".settings-nav-item", { hasText: "Notifications" }).click();
  const nBlock = page.locator(".settings-device", { hasText: label });
  await nBlock.getByRole("switch", { name: "Mirror notifications" }).click();
  await nBlock.getByRole("switch", { name: "Dismiss on the phone" }).click();
  await shot("features-02-settings-notifications-dark");
  await page.locator(".settings-nav-item", { hasText: "Clipboard" }).click();
  const cBlock = page.locator(".settings-device", { hasText: label });
  await cBlock.getByRole("switch", { name: "Send to this phone" }).click();
  await cBlock.getByRole("switch", { name: "Receive from this phone" }).click();
  await shot("features-03-settings-clipboard-dark");

  // ----- Phone side starts; it enables its own permissions -----
  const instrument = new Promise((done) => {
    const child = spawn(adb, ["-s", serial, "shell", "am", "instrument", "-w", "-r", "-e", "e2e", "features", "-e", "class", `${PKG}.FeaturesEndToEndTest`, `${PKG}.test/androidx.test.runner.AndroidJUnitRunner`]);
    let out = "";
    child.stdout.on("data", (c) => (out += c));
    child.on("exit", () => done(out));
  });
  check("phone permissions start off", /DEFAULTS share=false send=false receive=false/.test(await waitLog(/DEFAULTS/, 90000)));
  await waitLog(/READY/, 120000);
  check("both sides authorized notifications and clipboard", true);
  await shot("features-03b-connected-dark");

  // ----- Notifications -----
  await key("Control+3");
  await selectDevice();
  sh("cmd", "notification", "post", "-S", "bigtext", "-t", "'E2E title'", T1, "'E2E body text'");
  await waitLog(/MIRRORED/, 30000);
  const redacted = page.locator(".list-row", { hasText: "Shell" }).filter({ hasText: "Contents hidden on the phone" });
  await redacted.first().waitFor({ timeout: 30000 });
  check("a private notification is redacted by default (app name only)", (await page.locator(".list-row-title", { hasText: "E2E title" }).count()) === 0);
  await redacted.first().click();
  await shot("features-04a-notification-redacted-dark");
  sh("am", "broadcast", "-p", PKG, "-a", "io.github.hellcatxyz.openlink.test.E2E_CUE", "--es", "step", "previews");
  await waitLog(/PREVIEWS/, 60000);
  await page.locator(".list-row-title", { hasText: "E2E title" }).waitFor({ timeout: 30000 });
  check("a real Android notification appears on the PC (after the phone allowed private previews)", true);
  sh("cmd", "notification", "post", "-S", "bigtext", "-t", "'E2E title'", T1, "'E2E body updated'");
  await page.locator(".list-row-preview", { hasText: "E2E body updated" }).waitFor({ timeout: 30000 });
  check("an update replaces the notification on the PC", (await page.locator(".list-row-title", { hasText: "E2E title" }).count()) === 1);
  await page.locator(".list-row", { hasText: "E2E title" }).click();
  await shot("features-04-notifications-list-dark");
  await setTheme("light");
  await shot("features-04-notifications-list-light");
  await setTheme("dark");

  // ----- Windows toast: only when OpenLink is not in front; previews hidden by default -----
  const win = (cmd) =>
    ps(`Add-Type -Namespace W -Name U -MemberDefinition '[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);'; ` +
      `$p = Get-Process openlink | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1; if ($p) { [W.U]::ShowWindow($p.MainWindowHandle, ${cmd}) | Out-Null }`);
  win(6); // SW_MINIMIZE
  await page.waitForTimeout(800);
  // Toast check through Windows' own notification history for OpenLink's AppUserModelID; no
  // screen capture (it would record whatever else is on screen).
  const history = () =>
    ps(`$null = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]; ` +
      `[Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory('io.github.hellcatxyz.openlink') | ForEach-Object { $_.Tag }`)
      .split(/\r?\n/).filter(Boolean);
  const toastsBefore = history().length;
  sh("cmd", "notification", "post", "-t", "'E2E toast'", T3, "'private body'");
  await page.waitForTimeout(3000);
  const toastsAfter = history().length;
  check("a new notification raises a Windows toast while OpenLink is in the background", toastsAfter === toastsBefore + 1, `${toastsBefore} -> ${toastsAfter}`);
  win(4); // SW_SHOWNOACTIVATE: back on screen without taking focus from the user
  await page.waitForTimeout(800);
  try { removeOnPhone(T3); } catch {}

  sh("cmd", "notification", "post", "-t", "'E2E second'", T2, "'removed on the phone'");
  await page.locator(".list-row-title", { hasText: "E2E second" }).waitFor({ timeout: 30000 });
  removeOnPhone(T2);
  await page.locator(".list-row-title", { hasText: "E2E second" }).waitFor({ state: "detached", timeout: 30000 });
  check("removal on the phone removes it on the PC", true);

  await page.locator(".list-row", { hasText: "E2E title" }).click();
  await page.getByRole("button", { name: "Dismiss on phone" }).click();
  await page.locator(".list-row-title", { hasText: "E2E title" }).waitFor({ state: "detached", timeout: 30000 });
  const active = sh("cmd", "notification", "list");
  check("dismissing on the PC removes it from the phone", !active.includes(`|${T1}|`));

  // ----- Clipboard: phone to PC -----
  await waitLog(/PHONE_SENT/, 60000);
  await key("Control+4");
  await page.locator(".list-row", { hasText: "Von Android" }).first().click();
  await page.locator(".clip-text", { hasText: "Zeile 2" }).waitFor({ timeout: 30000 });
  await shot("features-05-clipboard-received-dark");
  await page.getByRole("button", { name: "Copy", exact: true }).click();
  await page.waitForTimeout(500);
  check("text from the phone is copied to the Windows clipboard unchanged", windowsClipboard() === PHONE_TEXT, JSON.stringify(windowsClipboard()));
  check("the phone sees it as applied", /PHONE_TO_PC APPLIED/.test(await waitLog(/PHONE_TO_PC/, 30000)));

  // ----- Clipboard: PC to phone -----
  await page.getByRole("button", { name: "Send text" }).click();
  await page.locator("textarea.compose-text").fill(PC_TEXT);
  await shot("features-06-compose-dark");
  await page.getByRole("button", { name: "Send" }).last().click();
  await waitLog(/PC_TO_PHONE OK/, 30000);
  check("text from the PC arrives on the phone unchanged (Unicode, tab, newline, spaces)", true);
  await waitLog(/COPIED/, 30000);
  await page.getByText("Copied on the phone").first().waitFor({ timeout: 30000 });
  check("the PC sees it copied on the phone", true);

  // ----- Automatic sending and loop prevention (with history on, so every transfer stays listed) -----
  await key("Control+,");
  await page.locator(".settings-nav-item", { hasText: "Clipboard" }).click();
  await page.getByRole("switch", { name: "Keep history" }).click();
  await page.locator(".settings-device", { hasText: label }).getByRole("switch", { name: "Send copies automatically" }).click();
  await page.getByRole("button", { name: "Turn on" }).click();
  await page.waitForTimeout(800);
  const outgoing = async () => (await invoke("get_features")).clipboard.filter((c) => c.direction === "outgoing").length;
  const before = await outgoing();
  windowsCopy(AUTO_TEXT);
  await waitLog(/AUTO/, 30000);
  await page.waitForTimeout(3000);
  check("one copy on Windows is sent once", (await outgoing()) === before + 1, `${before} -> ${await outgoing()}`);
  // OpenLink's own write (Copy of received text) must not be sent back.
  await key("Control+4");
  const after = await outgoing();
  await page.locator(".list-row", { hasText: "Von Android" }).first().click();
  await page.getByRole("button", { name: "Copy", exact: true }).click();
  await page.waitForTimeout(3000);
  check("OpenLink's own clipboard write is not sent back (no loop)", (await outgoing()) === after, `${after} -> ${await outgoing()}`);
  await shot("features-07-clipboard-list-dark");
  await setTheme("light");
  await shot("features-07-clipboard-list-light");
  await setTheme("dark");
  await page.getByRole("searchbox", { name: "Search clipboard history" }).fill("auto-sync");
  await page.waitForTimeout(300);
  check("history search finds the text", (await page.locator(".split-list .list-row").count()) === 1);
  await shot("features-07b-clipboard-search-dark");
  await page.getByRole("searchbox", { name: "Search clipboard history" }).fill("");
  await page.getByRole("button", { name: "Clear history" }).click();
  await page.getByRole("button", { name: "Clear history" }).last().click();
  await page.waitForTimeout(500);
  check("Clear history deletes the kept text", (await invoke("get_features")).clipboard.every((c) => c.state === "sending"));
  await key("Control+,");
  await page.locator(".settings-nav-item", { hasText: "Clipboard" }).click();
  await page.getByRole("switch", { name: "Keep history" }).click();
  await page.locator(".settings-device", { hasText: label }).getByRole("switch", { name: "Send copies automatically" }).click();

  // ----- Overview and palette -----
  await key("Control+1");
  await selectDevice();
  await page.locator(".feature-summary").waitFor();
  await shot("features-08-overview-dark");
  await key("Control+k");
  await page.keyboard.type("clipboard");
  await shot("features-09-palette-dark");
  await page.keyboard.press("Escape");

  // ----- Revocation -----
  await key("Control+,");
  await page.locator(".settings-nav-item", { hasText: "Notifications" }).click();
  await page.locator(".settings-device", { hasText: label }).getByRole("switch", { name: "Mirror notifications" }).click();
  await waitLog(/REVOKED/, 30000);
  const f = (await invoke("get_features")).devices.find((d) => d.id === device.id);
  check("turning mirroring off deletes mirrored notifications and stops the phone", f.notifications.length === 0 && !f.effective.notifications);

  const output = await instrument;
  logcat.kill();
  check("phone-side test passed", /OK \(1 test\)/.test(output), output.split("\n").slice(-3).join(" ").trim());
}
