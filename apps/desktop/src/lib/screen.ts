import { listen } from "@tauri-apps/api/event";
import { commands, type ScreenPreset, type ScreenStateView_Serialize } from "./bindings";
import { createStore } from "./store";

export type ScreenState = ScreenStateView_Serialize;

/** Stream state as the backend publishes it (on change, about once a second while streaming). */
export const screen = createStore<{ view: ScreenState | null }>({ view: null });
export const useScreen = screen.useStore;

let sync: Promise<void> | undefined;

/** Starts listening; called by the Screen page only, so idle windows do no screen work. */
export function startScreenSync() {
  return sync ??= (async () => {
    let received = false;
    const unlisten = await listen<ScreenState>("screen", (event) => {
      received = true;
      screen.set({ view: event.payload });
    });
    try {
      const view = await commands.getScreen();
      if (!received) screen.set({ view });
    } catch (error) {
      unlisten();
      throw error;
    }
  })().catch((error) => {
    sync = undefined;
    throw error;
  });
}

export const PRESETS: { value: ScreenPreset; label: string; detail: string }[] = [
  { value: "performance", label: "Performance", detail: "720p, 60 fps, 5 Mbit/s" },
  { value: "balanced", label: "Balanced", detail: "1080p, 60 fps, 10 Mbit/s" },
  { value: "battery_saver", label: "Battery saver", detail: "720p, 30 fps, 3 Mbit/s" },
];

const REASONS: Record<string, string> = {
  denied: "Declined on the phone",
  stopped_local: "Stopped on the phone",
  stopped_remote: "Stopped",
  ended_by_system: "Android ended sharing (screen locked or sharing stopped in Android)",
  revoked: "Screen sharing was turned off",
  disconnected: "The phone disconnected",
  timeout: "Nobody started sharing on the phone in time",
  encoder_failed: "The phone's video encoder failed",
  network: "The network could not keep up; the stream was ended instead of showing old video",
  busy: "The phone is busy",
  unsupported: "This phone cannot encode its screen",
  failed: "The stream failed",
};

export function endReason(reason: string | null | undefined) {
  return REASONS[reason ?? "failed"] ?? REASONS.failed;
}

/** Measured on this PC by the viewer. Nothing here is estimated. */
export interface ViewerStats {
  renderedFps: number;
  decodedFps: number;
  /** Pictures dropped by the viewer (decoder behind, waiting for an IDR, or superseded before paint). */
  dropped: number;
  /** Mean time from handing a picture to the decoder until it came out, ms. */
  decodeMs: number | null;
  decoder: "prefer-hardware" | "prefer-software" | null;
  codec: string | null;
  width: number;
  height: number;
}

const HEADER = 20;
const KIND_CONFIG = 1;

interface Pending {
  key: boolean;
  pts: number;
  data: Uint8Array<ArrayBuffer>;
}

const MAX_DECODING = 4;
type DecoderPreference = NonNullable<ViewerStats["decoder"]>;

/**
 * Decodes viewer packets with WebCodecs and paints the newest picture onto a canvas.
 * WebCodecs reports the requested acceleration hint; actual acceleration needs platform
 * diagnostics. A picture superseded before the next paint is closed unseen.
 */
interface ViewerTransport {
  read: (viewer: number) => Promise<unknown>;
  stop: (viewer: number) => Promise<unknown>;
  keyframe: (viewer: number) => Promise<unknown>;
}

export class ScreenViewer {
  private decoder: VideoDecoder | null = null;
  private codec: string | null = null;
  private generation = 0;
  private preference: DecoderPreference | null = null;
  private waitingKey = true;
  private latest: VideoFrame | null = null;
  private raf = 0;
  private closed = false;
  private lastKeyRequest = -Infinity;
  private viewer: number | undefined;
  private reportedAt = performance.now();
  private submitted = new Map<number, number>();
  private counters = { rendered: 0, decoded: 0, dropped: 0, decodeTotal: 0, decodeCount: 0 };
  private timer: number;
  private readonly ctx: CanvasRenderingContext2D | null;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    private readonly onStats: (s: ViewerStats) => void,
    private readonly onSize: (w: number, h: number) => void,
    private readonly onEnd: (error?: unknown) => void,
    private readonly transport: ViewerTransport = { read: commands.readScreenPacket, stop: commands.stopScreen, keyframe: commands.requestScreenKeyframe },
  ) {
    this.ctx = canvas.getContext("2d", { alpha: false, desynchronized: true });
    this.timer = window.setInterval(() => this.report(), 1000);
  }

  /** Exactly one binary IPC response in flight for this viewer. */
  async read(viewer: number) {
    this.viewer = viewer;
    if (this.closed) {
      this.stop();
      return;
    }
    try {
      while (!this.closed) {
        const packet: unknown = await this.transport.read(viewer);
        if (this.closed) return;
        if (!(packet instanceof ArrayBuffer)) throw new Error("Invalid screen packet response.");
        if (!packet.byteLength) break;
        this.packet(packet);
      }
      this.onEnd();
    } catch (error) {
      if (!this.closed) this.fail(error);
    }
  }

  private fail(error: unknown) {
    this.stop();
    this.onEnd(error);
  }

  stop() {
    this.close();
    if (this.viewer !== undefined) void this.transport.stop(this.viewer).catch(() => undefined);
  }

  async setQuality(preset: ScreenPreset) {
    if (this.viewer !== undefined) {
      await commands.setScreenQuality(this.viewer, { preset, short_side: null, fps: null, bitrate_kbps: null });
    }
  }

  private requestKeyframe() {
    const now = performance.now();
    if (now - this.lastKeyRequest < 500) return;
    if (this.viewer !== undefined) {
      this.lastKeyRequest = now;
      void this.transport.keyframe(this.viewer).catch(() => undefined);
    }
  }

  private packet(buffer: ArrayBuffer) {
    if (this.closed || buffer.byteLength < HEADER) return;
    const view = new DataView(buffer);
    const kind = view.getUint8(0);
    const key = (view.getUint8(1) & 1) === 1;
    const generation = view.getUint16(2);
    const pts = view.getFloat64(12);
    const payload = new Uint8Array(buffer, HEADER);
    if (kind === KIND_CONFIG) {
      const codec = new TextDecoder().decode(payload);
      // The backend validated the configuration; this is a second, cheap check.
      if (!/^avc1\.[0-9A-F]{6}$/.test(codec)) return;
      const sameCodec = codec === this.codec;
      this.codec = codec;
      this.generation = generation;
      this.configure(sameCodec ? this.preference ?? "prefer-hardware" : "prefer-hardware");
      return;
    }
    if (kind !== 0 || generation !== this.generation || !this.decoder) return;
    const behind = this.decoder.decodeQueueSize >= MAX_DECODING || this.submitted.size >= MAX_DECODING;
    if (!key && (this.waitingKey || behind)) {
      this.counters.dropped++;
      this.waitingKey = true;
      this.requestKeyframe();
      return;
    }
    if (key && behind) this.configure(this.preference ?? "prefer-hardware");
    this.decode({ key, pts, data: payload });
  }

  private decode(c: Pending) {
    const decoder = this.decoder;
    if (!decoder) return;
    try {
      const init: EncodedVideoChunkInit & { transfer: ArrayBuffer[] } = {
        type: c.key ? "key" : "delta", timestamp: c.pts, data: c.data, transfer: [c.data.buffer],
      };
      decoder.decode(new EncodedVideoChunk(init));
      if (c.key) this.waitingKey = false;
      this.submitted.set(c.pts, performance.now());
    } catch {
      this.counters.dropped++;
      this.waitingKey = true;
      this.requestKeyframe();
    }
  }

  private configure(preference: DecoderPreference) {
    if (this.closed || !this.codec) return;
    if (this.decoder && this.decoder.state !== "closed") this.decoder.close();
    this.decoder = null;
    this.counters.dropped += this.submitted.size;
    this.submitted.clear();
    if (this.latest) {
      this.latest.close();
      this.latest = null;
      this.counters.dropped++;
    }
    this.waitingKey = true;
    const codec = this.codec;
    try {
      const decoder = new VideoDecoder({
        output: (frame) => {
          if (this.decoder === decoder) this.output(frame);
          else frame.close();
        },
        error: (error) => {
          if (this.decoder !== decoder || this.closed) return;
          this.decoderFailed(preference, error);
        },
      });
      this.decoder = decoder;
      decoder.configure({ codec, hardwareAcceleration: preference, optimizeForLatency: true });
      this.preference = preference;
    } catch (error) {
      this.decoderFailed(preference, error);
    }
  }

  private decoderFailed(preference: DecoderPreference, error: unknown) {
    if (preference === "prefer-software") {
      this.fail(error);
      return;
    }
    this.configure("prefer-software");
    this.requestKeyframe();
  }

  private output(frame: VideoFrame) {
    if (this.closed) {
      frame.close();
      return;
    }
    this.counters.decoded++;
    const sent = this.submitted.get(frame.timestamp);
    if (sent !== undefined) {
      this.submitted.delete(frame.timestamp);
      this.counters.decodeTotal += performance.now() - sent;
      this.counters.decodeCount++;
    }
    if (this.latest) {
      this.latest.close();
      this.counters.dropped++;
    }
    this.latest = frame;
    if (!this.raf) this.raf = requestAnimationFrame(() => this.paint());
  }

  private paint() {
    this.raf = 0;
    const frame = this.latest;
    this.latest = null;
    if (!frame || !this.ctx) {
      frame?.close();
      return;
    }
    const w = frame.displayWidth;
    const h = frame.displayHeight;
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
      this.onSize(w, h);
    }
    this.ctx.drawImage(frame, 0, 0);
    frame.close();
    this.counters.rendered++;
  }

  private report() {
    const c = this.counters;
    const now = performance.now();
    const elapsed = (now - this.reportedAt) / 1000;
    this.reportedAt = now;
    this.onStats({
      renderedFps: Math.round(c.rendered / elapsed),
      decodedFps: Math.round(c.decoded / elapsed),
      dropped: c.dropped,
      decodeMs: c.decodeCount ? c.decodeTotal / c.decodeCount : null,
      decoder: this.preference,
      codec: this.codec,
      width: this.canvas.width,
      height: this.canvas.height,
    });
    this.counters = { rendered: 0, decoded: 0, dropped: c.dropped, decodeTotal: 0, decodeCount: 0 };
  }

  /** Releases the decoder, the last frame and the timer. */
  close() {
    if (this.closed) return;
    this.closed = true;
    window.clearInterval(this.timer);
    if (this.raf) cancelAnimationFrame(this.raf);
    this.latest?.close();
    this.latest = null;
    this.submitted.clear();
    if (this.decoder && this.decoder.state !== "closed") this.decoder.close();
    this.decoder = null;
    // Free the canvas backing store.
    this.canvas.width = 0;
    this.canvas.height = 0;
  }
}
