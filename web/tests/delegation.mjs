// An explicit live run uses both providers. Never include private text or provider keys here.
import { chromium } from "@playwright/test";
if (process.env.KATHA_LIVE_CHECK !== "yes")
  throw Error("Set KATHA_LIVE_CHECK=yes only for an authorized provider check");
const browser = await chromium.launch();
try {
  const page = await browser.newPage();
  await page.goto("http://localhost:9147");
  await page.getByRole("button", { name: "Settings" }).waitFor();
  await page.waitForFunction(
    () => !document.querySelector("button[aria-label='Settings']").disabled,
  );
  const result = await page.evaluate(
    async ({ story, askOnly }) => {
      const api = async (op, id) => {
        const r = await fetch("/api", {
          method: "POST",
          headers: { "Content-Type": "application/json", "X-Katha": "1" },
          body: JSON.stringify({ op, id }),
        });
        if (!r.ok) throw Error("Local session unavailable");
        return r.json();
      };
      const prefs = await api("state");
      let ownJob = "";
      try {
        if (!prefs.google || !prefs.nvidia || !prefs.writer)
          throw Error("Provider setup required");
        return await new Promise((resolve) => {
          const ws = new WebSocket("ws://localhost:9147/live", "katha-v1");
          let step = 0,
            seconds = 0,
            text = "",
            wpm = 0,
            started = 0,
            delegated = false,
            sources = 0,
            asked = false,
            notice = "",
            first = 0,
            closed = false;
          const done = (reason) => {
            if (closed) return;
            closed = true;
            clearTimeout(timer);
            ws.close();
            resolve({
              reason,
              model: prefs.voice,
              writer: prefs.writer,
              seconds,
              first,
              delegated,
              asked,
              sources,
              wpm,
              notice,
              answer: story ? text.slice(-125) : text.slice(0, 320),
            });
          };
          const timer = setTimeout(
            () => done("timeout"),
            story ? 140000 : 105000,
          );
          const prompt = (text) => {
            started = performance.now();
            ws.send(JSON.stringify({ text, captions: true }));
          };
          ws.onclose = () => done("closed");
          ws.onmessage = (e) => {
            const d = JSON.parse(e.data);
            if (d.error) return done(d.error);
            if (d.ready && !step) {
              step = 1;
              prompt(
                story
                  ? "मुझे चंद्रयान-3 की असली कहानी हिन्दी में सुनाओ।"
                  : "वेब पर खोजकर बताओ, चंद्रयान-3 किस साल चाँद पर उतरा? एक वाक्य में उत्तर दो।",
              );
            }
            if (d.notice && d.state === "Listening" && ownJob) {
              notice = d.notice;
              return done("writer error");
            }
            if (d.job) {
              ownJob = d.job;
              if (!story || !asked) return done("unexpected job");
            }
            if (d.caption) text += d.caption;
            if (d.notice !== undefined) notice = d.notice;
            if (d.delegated === true) delegated = true;
            if (d.delegated === false || d.notice?.includes("writing failed"))
              return done("provider error");
            if (d.discovery) sources = d.discovery.entries.length;
            if (d.wpm) wpm = d.wpm;
            if (d.pcm && (d.job || (!story && delegated))) {
              first ||= Math.round(performance.now() - started);
              seconds += atob(d.pcm).length / 48000;
            }
            if (d.turnEnd && seconds > 0) return done("completed");
            if (story && step === 1 && d.turnEnd && text.trim()) {
              asked = /मिनट|minute|कितनी देर|कितने समय/i.test(text);
              if (!asked) return done("missing duration question");
              if (askOnly) return done("duration asked");
              text = "";
              step = 2;
              prompt("एक मिनट में।");
            }
          };
        });
      } finally {
        // Only clean up the test story returned by this isolated call.
        if (ownJob && story) {
          const job = (await api("history")).find((x) => x[0] === ownJob);
          if (job && /चंद्रयान|Chandrayaan/i.test(job[1]))
            await api("delete", ownJob);
        }
        await api("revoke", prefs.device);
      }
    },
    {
      story: process.argv.includes("--story") || process.argv.includes("--ask"),
      askOnly: process.argv.includes("--ask"),
    },
  );
  console.log(result);
  if (
    result.reason !== "duration asked" &&
    (result.reason !== "completed" || !result.seconds)
  )
    process.exitCode = 1;
} finally {
  await browser.close();
}
