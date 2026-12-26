import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const bindings = read("../src/lib/bindings.ts");
const handlers = read("../src-tauri/src/main.rs").match(/collect_commands!\[([\s\S]*?)\]/)?.[1];
const manifest = read("../src-tauri/build.rs").match(/AppManifest::new\(\)\.commands\(&\[([\s\S]*?)\]/)?.[1];
const capability = JSON.parse(read("../src-tauri/capabilities/main.json"));

assert.ok(handlers, "Could not find the registered Tauri handlers");
assert.ok(manifest, "Could not find the Tauri command manifest");
const commands = [...bindings.matchAll(/__TAURI_INVOKE[^\n]*?\("(\w+)"/g)].map((match) => match[1]);
assert.ok(commands.length, "Could not find any IPC commands in the TypeScript bindings");

const registered = [...handlers.matchAll(/::(\w+)\s*,/g)].map((match) => match[1]);
const declared = [...manifest.matchAll(/"(\w+)"/g)].map((match) => match[1]);
const expectedPermissions = commands.map((name) => `allow-${name.replaceAll("_", "-")}`);
const appPermissions = capability.permissions.filter((name) => !name.includes(":"));

assert.deepEqual(registered.sort(), [...commands].sort(), "Registered handlers and IPC bindings differ");
assert.deepEqual(declared.sort(), [...commands].sort(), "Command manifest and IPC bindings differ");
assert.deepEqual(appPermissions.sort(), expectedPermissions.sort(), "Main capability and IPC bindings differ");
console.log(`Checked the IPC handler, manifest and main capability for ${commands.length} commands.`);
