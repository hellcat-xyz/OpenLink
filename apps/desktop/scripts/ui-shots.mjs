// Captures a small set of representative screenshots of the running app (see ui-check.mjs for
// how to start it with the DevTools port). Only pages without mirrored personal content are
// captured: Overview, Devices, Files and Settings. Theme switching sets the document attribute
// only; saved settings are not changed.
//   node scripts/ui-shots.mjs [outDir]
import { chromium } from "playwright-core";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

const outDir = process.argv[2] ?? "../../target/ui";
mkdirSync(outDir, { recursive: true });
const browser = await chromium.connectOverCDP("http://127.0.0.1:9222");
const page = browser.contexts()[0].pages().find((p) => !p.url().startsWith("devtools"));
if (!page) throw new Error("no page found in the WebView2 instance");

const shot = async (name) => {
  await page.waitForTimeout(300);
  const file = join(outDir, `${name}.png`);
  await page.screenshot({ path: file });
  console.log(file);
};
const views = { overview: "Control+1", devices: "Control+2", files: "Control+5", settings: "Control+Comma" };
for (const theme of ["dark", "light"]) {
  await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
  for (const [name, key] of Object.entries(views)) {
    await page.keyboard.press(key);
    await shot(`${theme}-${name}`);
  }
}
// Keyboard focus ring on the sidebar and the command palette.
await page.keyboard.press("Control+1");
await page.keyboard.press("Tab");
await page.keyboard.press("Tab");
await shot("light-focus");
await page.keyboard.press("Control+K");
await page.keyboard.type("send");
await shot("light-palette");
await page.keyboard.press("Escape");
await browser.close();
