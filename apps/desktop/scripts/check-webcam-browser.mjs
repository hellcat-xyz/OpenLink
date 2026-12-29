// Run during an approved synthetic emulator session. No frames leave the process.
import assert from "node:assert/strict";
import { chromium } from "playwright-core";

const browser = await chromium.launch({ channel: "msedge", headless: true });
try {
  const context = await browser.newContext();
  const origin = "http://127.0.0.1:19841";
  await context.grantPermissions(["camera"], { origin });
  await context.route("**/*", route => route.request().url() === origin + "/"
    ? route.fulfill({ contentType: "text/html", body: "<video autoplay muted></video>" })
    : route.abort());
  const page = await context.newPage();
  await page.goto(origin);
  const result = await page.evaluate(async () => {
    const devices = await navigator.mediaDevices.enumerateDevices();
    const camera = devices.find(d => d.kind === "videoinput" && d.label.startsWith("OpenLink Camera"));
    if (!camera) throw Error("OpenLink Camera missing from Chromium enumeration");
    const stream = await navigator.mediaDevices.getUserMedia({
      video: { deviceId: { exact: camera.deviceId }, width: 1280, height: 720 }, audio: false,
    });
    try {
      const video = document.querySelector("video");
      video.srcObject = stream;
      await video.play();
      const canvas = document.createElement("canvas");
      canvas.width = 32;
      canvas.height = 18;
      const ctx = canvas.getContext("2d", { willReadFrequently: true });
      return await new Promise((resolve, reject) => {
        let frames = 0, pictures = 0;
        const deadline = setTimeout(() => reject(Error("Timed out waiting for 60 presented frames")), 10000);
        function presented() {
          ctx.drawImage(video, 0, 0, 32, 18);
          const pixels = ctx.getImageData(0, 0, 32, 18).data;
          if (pixels.some((value, i) => i % 4 !== 3 && value > 32)) pictures++;
          if (++frames < 60) return video.requestVideoFrameCallback(presented);
          clearTimeout(deadline);
          resolve({ width: video.videoWidth, height: video.videoHeight, frames, pictures });
        }
        video.requestVideoFrameCallback(presented);
      });
    } finally {
      stream.getTracks().forEach(track => track.stop());
    }
  });
  console.log("Edge", browser.version(), result);
  assert.ok(result.pictures > 0, "Expected synthetic camera imagery");
} finally {
  await browser.close();
}
