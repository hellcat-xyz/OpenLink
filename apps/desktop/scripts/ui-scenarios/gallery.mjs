// Actual Windows WebView2 and MediaStore on the paired emulator. Seed the named,
// synthetic Gallery fixtures, authorize Gallery and file sending, and run:
// npm run ui:check -- ../../target/ui/gallery gallery
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { performance } from "node:perf_hooks";

const work = resolve(import.meta.dirname, "../../../../target/ui/gallery");
mkdirSync(work, { recursive: true });
const adb = join(process.env.LOCALAPPDATA, "Android", "Sdk", "platform-tools", "adb.exe");
const pkg = "io.github.hellcatxyz.openlink";

function memory() {
  const command = `
    $processes = @(Get-CimInstance Win32_Process -Filter "Name = 'openlink.exe' OR Name = 'msedgewebview2.exe'")
    $owned = [System.Collections.Generic.HashSet[int]]::new()
    $processes | Where-Object Name -EQ 'openlink.exe' | ForEach-Object { [void]$owned.Add($_.ProcessId) }
    do {
      $count = $owned.Count
      $processes | Where-Object { $owned.Contains($_.ParentProcessId) } | ForEach-Object { [void]$owned.Add($_.ProcessId) }
    } while ($owned.Count -gt $count)
    $total = Get-Process -Id @($owned) -ErrorAction SilentlyContinue | Measure-Object PrivateMemorySize64 -Sum
    [Math]::Round($total.Sum / 1MB, 1)
  `;
  const windowsPrivateMiB = Number(execFileSync("powershell", ["-NoProfile", "-Command", command], { encoding: "utf8" }).trim());
  const android = execFileSync(adb, ["-s", "emulator-5554", "shell", "dumpsys", "meminfo", pkg], { encoding: "utf8" });
  const pss = android.match(/TOTAL PSS:\s+(\d+)/)?.[1];
  return { windowsPrivateMiB, androidPssMiB: pss ? Math.round(Number(pss) / 102.4) / 10 : null };
}

export default async function scenario({ page, key, setTheme }) {
  const checks = [];
  const measurements = { listMs: [], firstThumbnailMs: [] };
  const check = (name, condition) => {
    assert.ok(condition, name);
    checks.push(name);
    console.log(`PASS ${name}`);
  };
  const photo = () => page.getByRole("button", { name: "Golden-valley.jpg", exact: true });
  await page.keyboard.press("Escape");
  await key("Control+8");
  await page.getByRole("heading", { name: "Gallery", exact: true }).waitFor();
  const emulator = page.locator(".gallery-page .page-actions .segment", { hasText: /^Android Emulator$/ });
  if (await emulator.count()) await emulator.click();
  await key("Control+1");
  await page.waitForTimeout(500);
  measurements.overview = memory();
  for (let attempt = 0; attempt < 5; attempt++) {
    const start = performance.now();
    await key("Control+8");
    await photo().waitFor({ timeout: 10000 });
    measurements.listMs.push(Math.round(performance.now() - start));
    await page.locator(".gallery-thumb img").first().waitFor({ timeout: 10000 });
    measurements.firstThumbnailMs.push(Math.round(performance.now() - start));
    if (attempt < 4) await key("Control+1");
  }
  await page.locator(".gallery-tile").first().waitFor();
  measurements.gallery = memory();
  check("Gallery loads a real MediaStore catalog and thumbnails", measurements.listMs.length === 5);

  const search = page.getByRole("textbox", { name: "Search by filename or album" });
  await page.getByRole("button", { name: "Albums & folders", exact: true }).click();
  await search.fill("OpenLink-landscapes");
  await page.getByRole("button", { name: "OpenLink-landscapes", exact: true }).click({ timeout: 6000 });
  await photo().waitFor();
  check("An actual MediaStore album opens", await page.locator(".gallery-tile").count() === 8);
  await photo().focus();
  await key("Space");
  check("Keyboard selection works", await page.getByText("1 selected", { exact: true }).isVisible());
  await page.getByRole("button", { name: "Clear selection" }).click();
  await page.getByRole("combobox", { name: "Sort gallery" }).selectOption("name");
  await photo().waitFor();
  await page.locator(".gallery-thumb img").last().waitFor({ timeout: 8000 });
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Emulation.setDeviceMetricsOverride", { width: 1130, height: 800, deviceScaleFactor: 1, mobile: false });
  await page.getByRole("combobox", { name: "Thumbnail size" }).selectOption("200");
  await page.mouse.move(10, 10);
  await page.waitForTimeout(180);
  const layout = await page.locator(".gallery-page").boundingBox();
  const row = await page.locator(".gallery-row").last().boundingBox();
  const viewport = page.viewportSize() ?? await page.evaluate(() => ({ width: innerWidth, height: innerHeight }));
  if (layout && row) {
    const clip = {
      x: Math.ceil(layout.x), y: Math.ceil(layout.y),
      width: Math.floor(Math.min(layout.width, viewport.width - layout.x)),
      height: Math.floor(Math.min(row.y + row.height + 16 - layout.y, viewport.height - layout.y)),
    };
    for (const theme of ["dark", "light"]) {
      await setTheme(theme);
      await page.screenshot({ path: join(work, `gallery-${theme}.png`), clip,
        style: ".gallery-page .page-header .segmented { visibility: hidden; }" });
    }
  }
  await setTheme("dark");
  await photo().click();
  await page.locator(".gallery-original").evaluate((image) => image.decode());
  check("Full-resolution photo decodes", await page.locator(".gallery-original").evaluate((image) => image.naturalWidth === 1200));
  await page.getByRole("button", { name: "Media information" }).click();
  await page.getByText("1200 × 800", { exact: true }).waitFor();
  await page.locator(".gallery-viewer").screenshot({ path: join(work, "gallery-photo.png") });
  await page.getByRole("button", { name: "Rotate clockwise" }).click();
  check("Rotation affects the viewer", await page.locator(".gallery-original").evaluate((image) => image.style.transform.includes("90deg")));
  await key("ArrowRight");
  check("Arrow key opens the next photo", await page.getByRole("dialog").getByRole("heading").innerText() !== "Golden-valley.jpg");
  await page.locator(".gallery-original").evaluate((image) => image.decode());
  await key("Escape");
  await page.locator(".gallery-viewer").waitFor({ state: "detached", timeout: 6000 });
  await cdp.send("Emulation.clearDeviceMetricsOverride");
  await cdp.detach();

  await page.getByRole("button", { name: "Videos", exact: true }).click();
  const motion = page.getByRole("button", { name: "Motion-study.mp4", exact: true });
  await motion.waitFor();
  const open = performance.now();
  await motion.click();
  const video = page.locator("video");
  measurements.video = await video.evaluate(async (element) => {
    const wait = (event) => Promise.race([
      new Promise((resolve) => element.addEventListener(event, resolve, { once: true })),
      new Promise((_, reject) => setTimeout(() => reject(new Error(`Video ${event} timeout`)), 5000)),
    ]);
    if (element.readyState < 2) await wait("loadeddata");
    await element.play();
    await new Promise((resolve) => setTimeout(resolve, 350));
    element.pause();
    const played = element.currentTime;
    const start = performance.now();
    const sought = wait("seeked");
    element.currentTime = element.duration * 0.78;
    await sought;
    return { seconds: element.duration, played, sought: element.currentTime, seekMs: Math.round(performance.now() - start) };
  });
  measurements.video.playAndSeekMs = Math.round(performance.now() - open);
  check("H.264 MP4 plays and seeks in WebView2", measurements.video.played > 0 && measurements.video.sought > 3);
  measurements.playback = memory();
  await key("Escape");
  await key("Control+1");
  await page.waitForTimeout(1200);
  measurements.afterLeaving = memory();
  const report = { checks, measurements };
  writeFileSync(join(work, "results.json"), JSON.stringify(report, null, 2) + "\n");
  console.log(JSON.stringify(measurements));
}
