import { chromium, expect } from "@playwright/test";
const browser = await chromium.launch();
try {
  for (const voice of ["gemini-live-1", "gemini-4-live"]) {
    const page = await browser.newPage({
      viewport: { width: 393, height: 852 },
      reducedMotion: "reduce",
    });
    let opens = 0;
    let link;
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
        return ctx.createMediaStreamDestination().stream;
      };
    });
    await page.routeWebSocket("**/live", (ws) => {
      link = ws;
      opens++;
      ws.send(JSON.stringify({ ready: true, state: "Listening" }));
    });
    await page.goto(`http://localhost:${process.env.KATHA_PORT || 9147}`);
    await page.getByText("Voice & privacy").waitFor();
    await page.getByText("Start Live Voice Call").click();
    await page.getByText("Listening").waitFor();
    await page.evaluate(() =>
      navigator.mediaDevices.dispatchEvent(new Event("devicechange")),
    );
    await expect(page.getByText(/Audio route changed/)).toBeVisible();
    link.send(JSON.stringify({ flush: true, gen: 10, state: "Paused" }));
    link.send(
      JSON.stringify({
        gen: 9,
        seq: 100,
        pcm: Buffer.alloc(48000, 3).toString("base64"),
      }),
    );
    await page.waitForTimeout(300);
    await expect(page.getByText("Paused")).toBeVisible();
    await link.close({ code: 1001 });
    await expect.poll(() => opens).toBe(2);
    await page.getByText("Listening").waitFor();
    await page.getByLabel("End call").click();
    await expect(page.getByText("Start Live Voice Call")).toBeVisible();
    console.log(
      voice,
      "device notification, stale packet rejection and reconnect passed",
    );
    await page.close();
  }
} finally {
  await browser.close();
}
