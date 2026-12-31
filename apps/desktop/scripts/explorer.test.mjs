// Render the production Files page with synthetic IPC data and no filesystem or external access.
// Run after npm run build. Uses the installed Edge runtime and an ephemeral loopback preview.
import { chromium } from "playwright-core";
import { preview } from "vite";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";

const server = await preview({ preview: { host: "127.0.0.1", port: 0, open: false } });
let browser;
try {
  browser = await chromium.launch({ channel: "msedge", headless: true });
  const page = await browser.newPage({ viewport: { width: 1060, height: 700 } });
  page.setDefaultTimeout(6000);
  const errors = [];
  page.on("pageerror", e => { errors.push(e.message); console.error(e.message); });
  const origin = "http://127.0.0.1:" + server.httpServer.address().port;
  await page.route("**/*", route => route.request().url().startsWith(origin) ? route.continue() : route.abort());
  await page.addInitScript(() => {
    localStorage.setItem("openlink.session", JSON.stringify({ view: "files" }));
    let current = 0;
    const devices = ["Pixel", "Galaxy"].map(id => ({ id, display_name: id, connection: "connected", permissions: {} }));
    const folder = (id, name, writable = true) => ({ id, name, folder: true, mime: "inode/directory", actions: writable ? ["create"] : [], modified: null, size: null });
    const files = Array.from({ length: 1200 }, (_, i) => ({
      id: "f" + i, name: "Report " + i + ".txt", folder: false, mime: "text/plain", modified: 1720000000000, size: i * 20,
      actions: ["copy", "rename", "move", "delete", "download"],
    }));
    window.calls = [];
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
      transformCallback: () => 1,
      invoke: async (cmd, args) => {
        if (cmd === "get_settings") return { theme: "dark" };
        if (cmd === "get_app_info") return { version: "test" };
        if (cmd === "get_engine") return { devices, revision: 1, status: {state:"ready"}, listener: {state:"listening"}, pairing: { state: "closed" } };
        if (cmd === "get_files") return { transfers: [], revision: 1 };
        if (cmd === "get_features") return { clipboard: [], devices: devices.map(({ id }) => ({
          id, supports_explorer: true, connected: true, effective: {}, media: { sessions: [] }, notifications: [], unseen: 0, explorer_epoch: 1,
        })), revision: 1 };
        if (cmd === "explorer_start") return ++current;
        if (cmd === "explorer_preview") return new TextEncoder().encode("<script>never executed</script>").buffer;
        if (cmd === "explorer_transfer") {
          window.transfer = args;
          window.progress = { device: "Pixel", viewer: args.viewer, bytes: 1024, total: 2048, completed: 0, skipped: 0, speed: 1024, result: null };
          return true;
        }
        if (cmd === "explorer_cancel") {
          if (args.viewer !== window.progress.viewer) throw Error("wrong lease");
          window.progress.result = "Transfer stopped";
        }
        if (cmd === "explorer_progress") return structuredClone(window.progress ?? null);
        if (cmd === "explorer_page") {
          const q = args.operation;
          window.calls.push(q);
          if (window.fail) throw Error("Phone unavailable");
          if (q.op === "roots") return { items: [folder("p", args.viewer === 1 ? "Documents" : "Work"), folder("r", "Archive", false)] };
          if (q.id === "slow") await new Promise(r => setTimeout(r, 350));
          const all = q.id === "p" ? [folder("slow", "Drafts"), ...files] : q.id === "slow" ? [folder("z", "Old response")] : [];
          return { items: all.slice(q.offset, q.offset + 96), next: q.offset + 96 < all.length ? q.offset + 96 : null };
        }
        return null;
      },
    };
  });
  await page.goto(origin);
  const button = name => page.getByRole("button", { name, exact: true });
  const option = name => page.getByRole("option").filter({ hasText: name }).first();
  const key = name => page.keyboard.press(name);
  await page.getByText("Browse", { exact: true }).click();
  await option("Archive").dblclick();
  await page.getByText("Empty folder", { exact: true }).waitFor();
  assert.equal(await button("Upload").count(), 0);
  await button("Back").click();
  await option("Documents").dblclick();
  await page.getByText("1201 items", { exact: true }).waitFor();
  assert.ok(await page.locator(".ex-scroll [role=option]").count() < 32);
  await option("Report 1.txt").click();
  await key("Control+a");
  await page.getByText("1201 selected", { exact: true }).waitFor();
  await key("Escape");
  await option("Report 1.txt").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Properties" }).click();
  await page.locator("pre").getByText("<script>never executed</script>").waitFor();
  await button("Close properties").click();
  await option("Report 1.txt").click();
  await key("F2");
  await page.getByRole("textbox", { name: "Name" }).waitFor();
  await key("Escape");
  await page.getByRole("listbox").focus();
  await key("Delete");
  await page.getByText("Delete permanently?", { exact: true }).waitFor();
  await button("Cancel").click();
  assert.equal(await page.evaluate(() => window.calls.some(q => q.op === "delete")), false);
  await page.getByRole("searchbox").fill("REPORT 1199");
  await page.getByText("1 item", { exact: true }).waitFor();
  await page.getByRole("searchbox").fill("");
  await page.getByRole("searchbox").fill("response");
  await page.getByLabel("Include subfolders").check();
  await option("Old response").waitFor();
  await page.getByRole("searchbox").fill("");
  await page.getByText("1201 items", { exact: true }).waitFor();
  await option("Report 1.txt").click();
  await key("Control+c");
  await key("Control+v");
  await page.getByText("Copy selection", {exact:true}).waitFor();
  await button("Cancel").click();
  await button("Download").click();
  await page.getByRole("dialog").getByRole("button", { name: /Choose/ }).click();
  await page.getByRole("progressbar", {name:"Bytes transferred"}).waitFor();
  assert.deepEqual(await page.evaluate(() => window.transfer.selection), {kind:"download", ids:["f1"]});
  await page.locator(".folder-progress").getByRole("button", {name:"Cancel"}).click();
  await page.getByText("Transfer stopped", {exact:true}).waitFor();
  await page.getByText("1201 items", {exact:true}).waitFor();
  await page.getByLabel("Sort by").selectOption("size");
  await button("Sort descending").click();
  await option("Report 1199.txt").waitFor();
  mkdirSync("../../target/explorer-ui", { recursive: true });
  await page.screenshot({ path: "../../target/explorer-ui/dark.png" });
  await option("Drafts").dblclick();
  await button("Back").click();
  await page.waitForTimeout(500);
  assert.equal(await option("Old response").count(), 0);
  await button("Grid view").click();
  await page.setViewportSize({ width: 800, height: 560 });
  await page.evaluate(() => document.documentElement.dataset.theme = "light");
  await page.waitForTimeout(250);
  await page.screenshot({ path: "../../target/explorer-ui/light.png" });
  await option("Drafts").dblclick();
  const current = page.locator(".ex-crumbs [aria-current=location]");
  await page.getByText("Old response", {exact:true}).waitFor();
  assert.equal(await current.innerText(), "Drafts");
  assert.ok(await current.evaluate(node => {
    const path = node.parentElement.getBoundingClientRect();
    const item = node.getBoundingClientRect();
    return item.right <= path.right + 1 && item.left >= path.left - 1;
  }));
  await page.getByText("Galaxy", { exact: true }).first().click();
  await option("Work").waitFor();
  assert.equal(await option("Report 1199.txt").count(), 0);
  await page.evaluate(() => { window.fail = true; });
  await button("Refresh").click();
  await page.getByText("Could not read this folder").waitFor();
  assert.deepEqual(errors, []);
  console.log("Explorer interaction checks passed");
} finally {
  await browser?.close();
  await server.close();
}
