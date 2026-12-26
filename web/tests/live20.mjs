import { chromium } from "@playwright/test";
import assert from "node:assert/strict";
assert.equal(process.env.KATHA_LIVE_CHECK, "yes");
const browser = await chromium.launch({ args: ["--mute-audio"] });
const page = await browser.newPage();
const api = (op, id) =>
  page.evaluate(
    async ({ op, id }) => {
      const r = await fetch("/api", {
        method: "POST",
        headers: { "Content-Type": "application/json", "X-Katha": "1" },
        body: JSON.stringify({ op, id }),
      });
      if (!r.ok) throw Error("API " + r.status);
      return r.json();
    },
    { op, id },
  );
let device, job, started;
const button = (name) => page.getByRole("button", { name, exact: true });
const prompt = async (text) => {
  await button("Keyboard").click({ timeout: 4000 });
  await page.getByLabel("Message", { exact: true }).fill(text);
  await button("Send").click();
};
try {
  await page.addInitScript(() => {
    const m = (window.metrics = {
      ready: 0,
      closed: 0,
      story: 0,
      other: 0,
      sections: [],
      verified: 0,
      unverified: 0,
      mic: 0,
      underrun: 0,
      overrun: 0,
      turns: 0,
      events: [],
      pcm: 0,
      played: 0,
    });
    const log = (event) =>
      m.events.push([
        Math.round((performance.now() - m.start) / 100) / 10,
        event,
      ]);
    navigator.mediaDevices.getUserMedia = async () => {
      const c = (window.silent = new AudioContext());
      await c.resume();
      const dest = c.createMediaStreamDestination(),
        src = c.createConstantSource();
      src.offset.value = 0;
      src.connect(dest);
      src.start();
      return dest.stream;
    };
    window.WebSocket = class extends WebSocket {
      constructor(...args) {
        super(...args);
        this.addEventListener("close", () => {
          m.closed++;
          log("closed");
        });
        this.addEventListener("message", (e) => {
          const d = JSON.parse(e.data);
          if (d.ready) {
            m.start ??= performance.now();
            m.ready++;
            log("ready");
          }
          if (d.error || d.notice)
            log(String(d.error || d.notice).slice(0, 105));
          if (d.job) m.job = d.job;
          if (d.verified !== undefined)
            m[d.verified ? "verified" : "unverified"]++;
          if (d.turnEnd) m.turns++;
          if (d.pcm) {
            if (d.job) {
              if (!m.pcm) log("first story PCM");
              m.pcm += atob(d.pcm).length / 48000;
            } else if (!m.ack) {
              m.ack = true;
              log("first conversation PCM");
            }
          }
        });
      }
      send(v) {
        if (typeof v !== "string") m.mic++;
        else {
          const d = JSON.parse(v);
          if (d.text) log("typed request");
          if (d.event === "underrun" || d.event === "overrun") m[d.event]++;
          if (d.played > 0 && d.job) {
            m.played = d.played;
            m.section = d.section;
          }
        }
        super.send(v);
      }
    };
    window.AudioWorkletNode = class extends AudioWorkletNode {
      constructor(...args) {
        super(...args);
        let prev = 0,
          key = "";
        this.port.addEventListener("message", ({ data: d }) => {
          if (d.played === undefined) return;
          const k = d.job + "/" + d.section;
          if (key !== k || d.played < prev) prev = 0;
          const delta = Math.max(0, d.played - prev) / 24000;
          prev = d.played;
          key = k;
          if (d.job) {
            if (!m.sections.includes(d.section)) {
              m.sections.push(d.section);
              log("playing " + d.section);
            }
            m.story += delta;
            m.last = performance.now();
          } else m.other += delta;
        });
        this.port.start();
      }
    };
  });
  await page.goto("http://localhost:9147");
  await page.waitForFunction(
    () =>
      document.querySelector("button[aria-label=Settings]")?.disabled === false,
  );
  const p = await api("state");
  device = p.device;
  console.log(p.voice, p.writer, p.limit, p.precise);
  assert(p.google && p.nvidia && p.limit >= 20 && !p.precise);
  const before = new Set((await api("history")).map((x) => x[0]));
  await button("Start Live Voice Call").click();
  await page.waitForFunction(() => window.metrics.ready > 0, null, {
    timeout: 30000,
  });
  started = performance.now();
  await prompt(
    "कथा, मुझे शिव पुराण से शिवलिंग की उत्पत्ति की पूरी कथा हिन्दी में बीस मिनट में सुनाओ, बिल्कुल एक अच्छे कथावाचक की तरह।",
  );
  let question = 0,
    answer = 0,
    resumed = false,
    lastReport = -60,
    failed = false,
    requestedRecovery = false;
  const elapsed = () => Math.floor((performance.now() - started) / 1000);
  while (elapsed() < 1200) {
    await page.waitForTimeout(1000);
    const m = await page.evaluate(() => ({
      ...window.metrics,
      events: window.metrics.events.splice(0),
      gap: (performance.now() - window.metrics.last) / 1000,
    }));
    if (m.job && !before.has(m.job)) job = m.job;
    if (m.events.length) console.log(JSON.stringify(m.events));
    if (elapsed() - lastReport >= 60 || elapsed() >= 1200) {
      const row = job && (await api("history")).find((x) => x[0] === job);
      if (row?.[2] === "failed") failed = true;
      console.log(
        JSON.stringify({
          s: elapsed(),
          ...m,
          job: !!job,
          events: undefined,
          status: row?.[2],
          error: row?.[6],
          parts: row?.[8],
        }),
      );
      lastReport = elapsed();
    }
    if (!(await button("End call").isVisible()))
      throw Error("Call ended early");
    if (
      !question &&
      (m.story >= 300 ||
        (elapsed() >= 300 && (failed || !m.story || m.gap > 60)))
    ) {
      question = elapsed();
      answer = m.other;
      await prompt("थोड़ा रुको, ब्रह्मा और विष्णु के बीच विवाद क्यों हुआ था?");
    } else if (
      question &&
      !resumed &&
      elapsed() - question >= 30 &&
      m.other > answer + 1 &&
      !failed &&
      m.story
    ) {
      resumed = true;
      await prompt("Okay, अब जहाँ रुके थे वहीं से continue करो।");
    } else if (
      !requestedRecovery &&
      !failed &&
      m.story &&
      m.gap > 65 &&
      (!question || resumed) &&
      m.sections.length < 20
    ) {
      requestedRecovery = true;
      await prompt("जहाँ रुके थे वहीं से कहानी आगे सुनाओ।");
    }
  }
  const summary = await page.evaluate(() => {
    const {
      ready,
      closed,
      story,
      other,
      sections,
      verified,
      unverified,
      underrun,
      overrun,
    } = window.metrics;
    return {
      ready,
      closed,
      story,
      other,
      sections,
      verified,
      unverified,
      underrun,
      overrun,
    };
  });
  console.log("end", elapsed(), {
    question,
    resumed,
    requestedRecovery,
    ...summary,
  });
  if (
    failed ||
    !resumed ||
    !summary.sections.includes(19) ||
    summary.story < 1080 ||
    summary.story > 1320 ||
    summary.unverified ||
    summary.verified < 20
  ) {
    console.error(
      "Incomplete story or timing, interruption, or verification target missed.",
    );
    process.exitCode = 1;
  }
} finally {
  if (await button("End call").isVisible()) await button("End call").click();
  await page.waitForTimeout(750);
  if (job) {
    const row = (await api("history")).find((x) => x[0] === job);
    if (row && row[5] === 20 && /शिव|shiva|linga/i.test(row[1]))
      await api("delete", job);
  }
  if (device) await api("revoke", device);
  await browser.close();
}
