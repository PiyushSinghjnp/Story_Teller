import { chromium, expect } from "@playwright/test";
const browser = await chromium.launch();
try {
  for (const voice of ["gemini-live-1", "gemini-4-live"]) {
    const page = await browser.newPage();
    await page.route("**/api", (r) =>
      r.fulfill({
        json:
          r.request().postDataJSON().op === "state"
            ? { device: "fixture", voice, google: true }
            : [],
      }),
    );
    await page.addInitScript(() => {
      navigator.mediaDevices.getUserMedia = async () => {
        const ctx = new AudioContext();
        const dest = ctx.createMediaStreamDestination();
        window.near = () => {
          const o = ctx.createOscillator(),
            g = ctx.createGain();
          o.frequency.value = 390;
          g.gain.value = 0.055;
          o.connect(g).connect(dest);
          o.start();
          o.stop(ctx.currentTime + 0.27);
        };
        return dest.stream;
      };
    });
    let link,
      cut,
      started = false,
      frames = 0;
    await page.routeWebSocket("**/live", (ws) => {
      link = ws;
      ws.onMessage((m) => {
        if (typeof m !== "string") frames++;
        else if (JSON.parse(m).cut) cut = JSON.parse(m);
        else if (JSON.parse(m).event === "first played") started = true;
      });
      ws.send(JSON.stringify({ ready: true, state: "Listening" }));
    });
    await page.goto("http://localhost:9147");
    await page.getByText("Voice & privacy").waitFor();
    await page.getByText("Start Live Voice Call").click();
    await page.getByText("Listening").waitFor();
    const pcm = Buffer.alloc(48000 * 3, 3).toString("base64");
    const send = (gen, seq, job) =>
      link.send(JSON.stringify({ gen, seq, job, section: 0, pcm }));
    send(8, 1, "story");
    await page.getByText("Narrating").waitFor();
    await expect.poll(() => frames).toBeGreaterThan(6);
    await expect.poll(() => started).toBe(true);
    await page.evaluate(() => window.near());
    await expect.poll(() => cut?.gen).toBe(8);
    const previous = frames;
    send(8, 2, "story");
    await page.waitForTimeout(220);
    await expect(page.getByText("Interrupted")).toBeVisible();
    expect(frames).toBeGreaterThan(previous);
    link.send(JSON.stringify({ flush: true, gen: 9, state: "Listening" }));
    send(9, 3, "");
    await page.getByText("Answering").waitFor();
    send(8, 4, "story");
    await page.waitForTimeout(250);
    await expect(page.getByText("Answering")).toBeVisible();
    await page.getByLabel("End call").click();
    await page.close();
    console.log(
      voice,
      "overlap, local stop, continued capture, stale audio and new reply passed",
    );
  }
} finally {
  await browser.close();
}
