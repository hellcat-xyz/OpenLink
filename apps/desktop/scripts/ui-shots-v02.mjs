// Screenshots of the v0.2 surfaces (Media page, device controls, device settings) of the running
// app started with the DevTools port (see ui-check.mjs). No personal content is captured.
//   node scripts/ui-shots-v02.mjs [outDir]
import { chromium } from "playwright-core";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

const outDir = process.argv[2] ?? "../../target/ui";
mkdirSync(outDir, { recursive: true });
const browser = await chromium.connectOverCDP("http://127.0.0.1:9222");
const page = browser.contexts()[0].pages().find((p) => !p.url().startsWith("devtools"));
if (!page) throw new Error("no page found in the WebView2 instance");
for (const theme of ["dark", "light"]) {
  await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
  for (const [name, key] of [["media", "Control+6"], ["devices", "Control+2"]]) {
    await page.keyboard.press(key);
    await page.waitForTimeout(400);
    const file = join(outDir, `v02-${name}-${theme}.png`);
    await page.screenshot({ path: file });
    console.log(file);
  }
}
await browser.close();
