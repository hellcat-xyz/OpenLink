import assert from "node:assert/strict";
import { getEventListeners } from "node:events";
import { test } from "node:test";
import { Thumbnails } from "../src/features/gallery/thumbnails.ts";

const live = () => new AbortController().signal;

test("thumbnail cache evicts by byte budget and releases object URLs", async () => {
  let loads = 0;
  const cache = new Thumbnails(async () => { loads++; return new ArrayBuffer(128 * 1024); });
  try {
    const signal = live();
    const oldest = await cache.load("oldest", signal);
    assert.equal(getEventListeners(signal, "abort").length, 0);
    const kept = await cache.load("kept", live());
    for (let i = 0; i < 126; i++) await cache.load(String(i), live());
    assert.equal(await cache.load("kept", live()), kept);
    await cache.load("newest", live());
    assert.equal(loads, 129);
    await assert.rejects(fetch(oldest));
    assert.equal((await fetch(kept)).status, 200);
    cache.clear();
    await assert.rejects(fetch(kept));
  } finally {
    cache.clear();
  }
});

test("thumbnail queue bounds concurrency, cancels queued work, and drops obsolete bytes", async () => {
  const calls = new Map();
  const cache = new Thumbnails((id) => new Promise((resolve) => calls.set(id, resolve)));
  const abort = new AbortController();
  const first = cache.load("first", live());
  const second = cache.load("second", live());
  const queued = cache.load("queued", abort.signal);
  const clearedSignal = live();
  const cleared = cache.load("cleared", clearedSignal);
  assert.deepEqual([...calls.keys()], ["first", "second"]);
  abort.abort();
  assert.equal(await queued, null);
  cache.clear();
  assert.equal(await cleared, null);
  assert.equal(getEventListeners(clearedSignal, "abort").length, 0);
  for (const complete of calls.values()) complete(new ArrayBuffer(64));
  assert.deepEqual(await Promise.all([first, second]), [null, null]);
  assert.equal(calls.has("queued"), false);
});
