// Captures screenshots of the running Tauri app (not a browser copy of the frontend).
//
// Start the app with the WebView2 DevTools port open:
//   $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9222"; npm run tauri dev
// then run: npm run ui:check -- [outDir] [scenario]
//
// Scenarios: "shell" (default) walks the main views in both themes and two window sizes.
// Theme switching here sets the document attribute only; it does not change saved settings.
import { chromium } from "playwright-core";
import { mkdirSync } from "node:fs";
import { join } from "node:path";

const outDir = process.argv[2] ?? "../../target/ui";
const scenario = process.argv[3] ?? "shell";
mkdirSync(outDir, { recursive: true });

const browser = await chromium.connectOverCDP("http://127.0.0.1:9222");
const context = browser.contexts()[0];
const page = context.pages().find((p) => !p.url().startsWith("devtools")) ?? context.pages()[0];
if (!page) throw new Error("no page found in the WebView2 instance");

const shot = async (name) => {
  await page.waitForTimeout(250);
  const file = join(outDir, `${name}.png`);
  await page.screenshot({ path: file });
  console.log(file);
};
const setTheme = (theme) =>
  page.evaluate((t) => {
    document.documentElement.dataset.theme = t;
  }, theme);
const key = (combo) => page.keyboard.press(combo);

async function views(prefix) {
  await key("Control+1");
  await shot(`${prefix}-overview`);
  await key("Control+2");
  await shot(`${prefix}-devices`);
  await key("Control+3");
  await shot(`${prefix}-notifications`);
  await key("Control+4");
  await shot(`${prefix}-clipboard`);
  await key("Control+,");
  await shot(`${prefix}-settings-general`);
  await page.getByRole("button", { name: "Appearance" }).click();
  await shot(`${prefix}-settings-appearance`);
  await key("Control+f");
  await page.keyboard.type("tray");
  await shot(`${prefix}-settings-search`);
  await page.keyboard.press("Escape");
  await key("Control+k");
  await shot(`${prefix}-palette`);
  await page.keyboard.type("theme");
  await shot(`${prefix}-palette-filtered`);
  await page.keyboard.press("Escape");
  await key("Control+1");
}

const extra = scenario === "shell" ? null : await import(`./ui-scenarios/${scenario}.mjs`);

if (extra) {
  await extra.default({ page, shot, setTheme, key });
} else {
  for (const theme of ["dark", "light"]) {
    await setTheme(theme);
    await views(theme);
  }
}

await browser.close();
