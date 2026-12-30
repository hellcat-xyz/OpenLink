const MAX_BYTES = 16 * 1024 * 1024;
const MAX_ENTRIES = 256;
const CONCURRENT = 2;

interface Thumbnail {
  url: string;
  bytes: number;
}

interface Work {
  id: string;
  signal: AbortSignal;
  resolve: (url: string | null) => void;
}

/** Memory-only and owned by the mounted gallery. Queued work follows visible grid cells. */
export class Thumbnails {
  private cache = new Map<string, Thumbnail>();
  private bytes = 0;
  private queue: Work[] = [];
  private active = 0;
  private generation = 0;

  private request: (id: string) => Promise<unknown>;

  constructor(request: (id: string) => Promise<unknown>) {
    this.request = request;
  }

  load(id: string, signal: AbortSignal): Promise<string | null> {
    if (signal.aborted) return Promise.resolve(null);
    const cached = this.cache.get(id);
    if (cached) {
      this.cache.delete(id);
      this.cache.set(id, cached);
      return Promise.resolve(cached.url);
    }
    return new Promise((resolve) => {
      const abort = () => {
        const index = this.queue.indexOf(work);
        if (index !== -1) this.queue.splice(index, 1);
        work.resolve(null);
      };
      const work: Work = {
        id, signal,
        resolve: (url) => {
          signal.removeEventListener("abort", abort);
          resolve(url);
        },
      };
      signal.addEventListener("abort", abort, { once: true });
      if (this.queue.length >= 128) this.queue.shift()?.resolve(null);
      this.queue.push(work);
      this.drain();
    });
  }

  clear() {
    this.generation++;
    for (const work of this.queue.splice(0)) work.resolve(null);
    for (const cached of this.cache.values()) URL.revokeObjectURL(cached.url);
    this.cache.clear();
    this.bytes = 0;
  }

  private drain() {
    while (this.active < CONCURRENT && this.queue.length > 0) {
      const work = this.queue.shift()!;
      if (work.signal.aborted) {
        work.resolve(null);
        continue;
      }
      const previous = this.cache.get(work.id);
      if (previous) {
        work.resolve(previous.url);
        continue;
      }
      this.active++;
      const generation = this.generation;
      void this.request(work.id).then((data) => {
        if (work.signal.aborted || generation !== this.generation || !(data instanceof ArrayBuffer) || data.byteLength === 0) {
          work.resolve(null);
          return;
        }
        const existing = this.cache.get(work.id);
        if (existing) {
          work.resolve(existing.url);
          return;
        }
        const url = URL.createObjectURL(new Blob([data], { type: "image/jpeg" }));
        this.cache.set(work.id, { url, bytes: data.byteLength });
        this.bytes += data.byteLength;
        while (this.cache.size > MAX_ENTRIES || this.bytes > MAX_BYTES) {
          const first = this.cache.entries().next().value;
          if (!first) break;
          const [id, entry] = first;
          this.cache.delete(id);
          this.bytes -= entry.bytes;
          URL.revokeObjectURL(entry.url);
        }
        work.resolve(url);
      }, () => work.resolve(null)).finally(() => {
        this.active--;
        this.drain();
      });
    }
  }
}
