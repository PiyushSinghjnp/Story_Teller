// Run explicitly against an idle local instance. One real Gemini call uses quota.
import { chromium } from "@playwright/test";
if (process.env.KATHA_LIVE_CHECK !== "yes")
  throw Error("Set KATHA_LIVE_CHECK=yes to authorize a short Live test");
const browser = await chromium.launch();
try {
  const page = await browser.newPage();
  await page.goto("http://localhost:9147");
  await page
    .getByRole("button", { name: "Voice & privacy" })
    .or(page.getByRole("button", { name: /Resume ·/ }))
    .first()
    .waitFor({ timeout: 9000 });
  const result = await page.evaluate(async () => {
    const api = async (op, id) => {
      const response = await fetch("/api", {
        method: "POST",
        headers: { "content-type": "application/json", "x-katha": "1" },
        body: JSON.stringify({ op, id }),
      });
      if (!response.ok) throw Error("Pairing required");
      return response.json();
    };
    const state = await api("state");
    try {
      if (!state.google) throw Error("No Gemini key");
      return await new Promise((resolve, reject) => {
        const ws = new WebSocket("ws://localhost:9147/live", "katha-v1");
        let requested = false,
          chapters = 0,
          seconds = 0,
          text = "",
          asked = 0,
          source = "",
          first = null;
        const done = (reason) => {
          clearTimeout(timer);
          ws.close();
          resolve({
            model: state.voice,
            reason,
            source,
            chapters,
            seconds,
            first,
            transcript: text.slice(0, 650),
          });
        };
        const timer = setTimeout(() => done("timeout"), 42000);
        ws.onclose = () => done("disconnected");
        ws.onmessage = (event) => {
          const d = JSON.parse(event.data);
          if (d.error) return done(d.error);
          if (d.ready && !requested) {
            requested = true;
            asked = performance.now();
            ws.send(
              JSON.stringify({
                captions: true,
                text: "शिव पुराण की तीन अलग-अलग कहानियों की लिस्ट दो। सिर्फ नाम हिंदी में बताओ, अभी कहानी शुरू मत करना।",
              }),
            );
          }
          if (d.job) return done("unexpected job");
          if (d.discovery) {
            chapters = d.discovery.entries.length;
            source = d.discovery.source;
          }
          if (d.caption) text += d.caption;
          if (d.pcm && chapters) {
            first ??= Math.round(performance.now() - asked);
            seconds += atob(d.pcm).length / 48000;
          }
          if (d.turnEnd && seconds > 0) done("completed");
        };
      });
    } finally {
      await api("revoke", state.device);
    }
  });
  console.log(result);
  if (
    result.reason !== "completed" ||
    result.seconds <= 0 ||
    result.chapters < 3
  )
    process.exitCode = 1;
} finally {
  await browser.close();
}
