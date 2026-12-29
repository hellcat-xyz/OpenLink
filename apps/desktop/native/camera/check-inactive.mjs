// Verify OS enumeration and neutral sample delivery. Registration must already exist.
import { spawn, spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

const dir = fileURLToPath(new URL("../../../../target/camera/", import.meta.url));
const sixty = process.argv.includes("--60fps");
const host = spawn(join(dir, "OpenLinkCameraHost.exe"), sixty ? ["--60fps"] : [], { windowsHide: true });
host.stderr.pipe(process.stderr);
let checked = false;
const timer = setTimeout(() => host.kill(), 20000);
host.stdout.once("data", () => {
  const check = spawnSync(join(dir, "CameraCheck.exe"), [sixty ? "--system60" : "--system"], {
    timeout: 10000, windowsHide: true, stdio: "inherit",
  });
  checked = check.status === 0;
  host.stdin.end();
});
host.on("exit", (code) => {
  clearTimeout(timer);
  process.exitCode = checked && code === 0 ? 0 : 1;
});
