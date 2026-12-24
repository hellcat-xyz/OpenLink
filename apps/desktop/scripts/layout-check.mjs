// Checks the layout of the running app at several window sizes, display scales, sidebar states
// and themes (start the app as described in ui-check.mjs). Reports horizontal overflow and
// clipped controls, and saves screenshots. Window size is emulated through the DevTools
// protocol; saved settings are not changed, and the sidebar is returned to its starting state.
//   node scripts/layout-check.mjs [outDir] [--readme]
// --readme saves only the README set to docs/assets and hides the address and device ID rows.
import { chromium } from "playwright-core";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

const readme = process.argv.includes("--readme");
const outDir = process.argv.find((a, i) => i > 1 && !a.startsWith("--")) ?? (readme ? "../../docs/assets" : "../../target/ui/layout");
mkdirSync(outDir, { recursive: true });
const browser = await chromium.connectOverCDP("http://127.0.0.1:9222");
const page = browser.contexts()[0].pages().find((p) => !p.url().startsWith("devtools"));
if (!page) throw new Error("no page found in the WebView2 instance");
const cdp = await page.context().newCDPSession(page);

const SIZES = {
  min: { width: 760, height: 520, deviceScaleFactor: 1 },
  normal: { width: 1040, height: 680, deviceScaleFactor: 1 },
  max: { width: 1920, height: 1032, deviceScaleFactor: 1 },
  // A maximized window on a 1920x1080 display at 150% scaling.
  scaled: { width: 1280, height: 688, deviceScaleFactor: 1.5 },
};
const VIEWS = { overview: "1", devices: "2", notifications: "3", clipboard: "4", files: "5", settings: "Comma" };

const setSize = (s) => cdp.send("Emulation.setDeviceMetricsOverride", { ...s, mobile: false });
const collapsed = () => page.evaluate(() => document.querySelector(".shell")?.getAttribute("data-sidebar") === "collapsed");
async function setCollapsed(want) {
  if ((await collapsed()) !== want) {
    await page.mouse.click(5, 5); // focus the page, not a text field
    await page.keyboard.press("Control+B");
  }
  await page.waitForTimeout(250);
}
const setTheme = (t) => page.evaluate((theme) => (document.documentElement.dataset.theme = theme), t);

/** Elements that scroll sideways or controls cut off by their container. */
const problems = () =>
  page.evaluate(() => {
    const out = [];
    if (document.documentElement.scrollWidth > window.innerWidth + 1) out.push("document scrolls horizontally");
    for (const el of document.querySelectorAll(".content *")) {
      const style = getComputedStyle(el);
      if (/(auto|scroll)/.test(style.overflowX) && el.scrollWidth > el.clientWidth + 1)
        out.push(`horizontal scroll: ${el.className}`);
    }
    const main = document.querySelector(".content")?.getBoundingClientRect();
    for (const el of document.querySelectorAll(".content button, .content input, .content [role=switch]")) {
      const r = el.getBoundingClientRect();
      if (main && r.width > 0 && r.right > main.right + 1) out.push(`clipped control: ${el.textContent?.trim().slice(0, 30)}`);
    }
    return [...new Set(out)];
  });

const sanitize = () =>
  page.evaluate(() => {
    for (const row of document.querySelectorAll(".detail-row")) {
      if (/^(Address|Device ID)$/.test(row.querySelector("dt")?.textContent ?? "")) row.remove();
    }
    // Device switchers list the names of every paired phone; only the emulator may appear.
    for (const control of document.querySelectorAll(".content .segmented")) {
      const labels = [...control.querySelectorAll(".segment")].map((s) => s.textContent?.trim());
      if (labels.includes("Android Emulator")) control.remove();
    }
  });

const shot = async (name) => {
  await page.waitForTimeout(250);
  if (readme) await sanitize();
  const file = join(outDir, `${name}.png`);
  await page.screenshot({ path: file });
  console.log(file);
};

const initial = await collapsed();
const initialTheme = await page.evaluate(() => document.documentElement.dataset.theme ?? "dark");
let failures = 0;
if (readme) {
  await setSize({ width: 1240, height: 760, deviceScaleFactor: 1 });
  await setCollapsed(false);
  for (const [theme, view] of [["dark", "overview"], ["light", "overview"], ["dark", "files"], ["dark", "settings"]]) {
    await setTheme(theme);
    await page.keyboard.press(`Control+${VIEWS[view]}`);
    await shot(`${view}-${theme}`);
  }
} else {
  for (const [sizeName, size] of Object.entries(SIZES)) {
    await setSize(size);
    for (const isCollapsed of [false, true]) {
      await setCollapsed(isCollapsed);
      for (const theme of sizeName === "normal" || sizeName === "max" ? ["dark", "light"] : ["dark"]) {
        await setTheme(theme);
        for (const [view, key] of Object.entries(VIEWS)) {
          await page.keyboard.press(`Control+${key}`);
          await page.waitForTimeout(200);
          const found = await problems();
          if (found.length) {
            failures++;
            console.log(`FAIL ${sizeName} ${isCollapsed ? "collapsed" : "expanded"} ${theme} ${view}: ${found.join("; ")}`);
          }
          if (theme === "dark" || view === "overview") await shot(`${sizeName}-${isCollapsed ? "collapsed" : "expanded"}-${theme}-${view}`);
        }
      }
    }
  }
  console.log(failures ? `${failures} layout problems` : "no layout problems found");
}
await cdp.send("Emulation.clearDeviceMetricsOverride");
await setCollapsed(initial);
await setTheme(initialTheme);
await browser.close();
