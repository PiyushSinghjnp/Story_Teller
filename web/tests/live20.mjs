import { chromium } from "@playwright/test";
import assert from "node:assert/strict";
assert.equal(process.env.KATHA_LIVE_CHECK, "yes");
const pause = process.argv.includes("--pause");
const ten = process.argv.includes("--ten");
const questionTest = ten || process.argv.includes("--question");
assert(!(questionTest && pause));
const fiction = questionTest || pause || process.argv.includes("--fiction");
const minutes = ten ? 10 : fiction ? 1 : 20;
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
  await page.addInitScript(
    ({ minutes, questionTest }) => {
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
              this.send(JSON.stringify({ captions: true }));
              log("ready");
            }
            if (d.error || d.notice)
              log(String(d.error || d.notice).slice(0, 105));
            if (d.job) m.job = d.job;
            if (d.job && d.state === "Preparing" && d.flush)
              m.accepted ??= performance.now();
            if (d.delegated === true && m.question) m.delegated = true;
            if (
              d.pcm &&
              !d.job &&
              m.question &&
              !m.resume &&
              m.answerGen !== d.gen
            ) {
              m.answerGen = d.gen;
              m.answerTurns = (m.answerTurns || 0) + 1;
            }
            if (d.caption && m.question && !m.resume) {
              m.answerText = (m.answerText || "") + d.caption;
              m.answered = (
                questionTest
                  ? /पत्र|चिट्ठी|खत|letter/i
                  : /ब्रह्म|विष्ण|Brahm|Vishnu/i
              ).test(m.answerText);
            }
            if (d.verified !== undefined && d.section === minutes - 1) {
              m.endSamples = d.samples;
              m.ends = (m.ends || 0) + 1;
            }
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
            if (d.text) {
              log("typed request");
              m.request ??= performance.now();
              if (d.text.includes("रुको")) {
                m.question = performance.now();
                m.qCursor = [m.section, m.played];
              }
              if (d.text.includes("continue")) m.resume = performance.now();
            }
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
            const k = d.gen + "/" + d.job + "/" + d.section;
            if (key !== k || d.played < prev) prev = d.base || 0;
            const delta = Math.max(0, d.played - prev) / 24000;
            prev = d.played;
            key = k;
            if (!delta) return;
            if (d.job) {
              m.firstMs ??= Math.round(performance.now() - m.request);
              if (m.resume && !m.rCursor)
                m.rCursor = [d.section, Math.round(d.played - delta * 24000)];
              else if (m.render !== undefined && (!m.question || m.rCursor))
                m.maxGapMs = Math.max(
                  m.maxGapMs || 0,
                  Math.round(1000 * (d.time - m.render - delta)),
                );
              m.render = d.time;
              m.current = d.section;
              m.offset = d.played;
              if (!m.sections.includes(d.section)) {
                m.sections.push(d.section);
                log("playing " + d.section);
              }
              m.story += delta;
              m.last = performance.now();
            } else {
              m.other += delta;
              const began = performance.now() - delta * 1000;
              if (
                m.accepted &&
                began >= m.accepted &&
                !m.firstMs &&
                !m.question
              )
                m.ackMs ??= Math.round(began - m.accepted);
              if (m.question) m.lastAnswer = performance.now();
            }
          });
          this.port.start();
        }
      };
    },
    { minutes, questionTest },
  );
  await page.goto("http://localhost:9147");
  await page.waitForFunction(
    () =>
      document.querySelector("button[aria-label=Settings]")?.disabled === false,
  );
  const p = await api("state");
  device = p.device;
  console.log(p.voice, p.writer, p.limit, p.precise);
  assert(p.google && p.nvidia && p.limit >= minutes && !p.precise);
  const before = new Set((await api("history")).map((x) => x[0]));
  await button("Start Live Voice Call").click();
  await page.waitForFunction(() => window.metrics.ready > 0, null, {
    timeout: 30000,
  });
  started = performance.now();
  await prompt(
    ten
      ? "मुझे दस मिनट की एक मौलिक रोमांचक कहानी हिंदी में सुनाओ। शुरुआत में मीरा को एक नीले बादल से एक चिट्ठी मिलती है। रहस्य धीरे धीरे खुले और कहानी का पूरा अंत हो।"
      : questionTest
        ? "मुझे एक मिनट की मौलिक कहानी हिंदी में सुनाओ। पहले वाक्य में मीरा को एक नीले बादल से एक चिट्ठी मिलती है। कहानी का पूरा अंत हो।"
        : fiction
          ? "एक मिनट की मौलिक कहानी सुनाओ, सोने से पहले एक बच्चे और बादल की कहानी हिन्दी में।"
          : "कथा, मुझे शिव पुराण से शिवलिंग की उत्पत्ति की पूरी कथा हिन्दी में बीस मिनट में सुनाओ, बिल्कुल एक अच्छे कथावाचक की तरह।",
  );
  let question = 0,
    answer = 0,
    resumed = false,
    lastReport = -60,
    failed = false,
    requestedRecovery = false;
  const elapsed = () => Math.floor((performance.now() - started) / 1000);
  while (elapsed() < minutes * 70 + 150) {
    await page.waitForTimeout(250);
    const m = await page.evaluate(() => ({
      ...window.metrics,
      events: window.metrics.events.splice(0),
      answerGap: (performance.now() - window.metrics.lastAnswer) / 1000,
      gap: (performance.now() - window.metrics.last) / 1000,
    }));
    if (m.job && !before.has(m.job)) job = m.job;
    if (m.events.length) console.log(JSON.stringify(m.events));
    if (elapsed() - lastReport >= 15 || m.events.length) {
      const row = job && (await api("history")).find((x) => x[0] === job);
      if (row?.[2] === "failed") {
        failed = true;
        console.log("writer failed", row[6], row[8]);
        break;
      }
      if (!job && elapsed() > 60) throw Error("No handoff");
      if (row && row[5] !== minutes) throw Error("Wrong duration");
      console.log(
        JSON.stringify({
          s: elapsed(),
          ...m,
          answerText: undefined,
          job: !!job,
          events: undefined,
          status: row?.[2],
          error: row?.[6],
          parts: row?.[8],
        }),
      );
      lastReport = elapsed();
    }
    if (
      m.endSamples &&
      m.current === minutes - 1 &&
      m.offset >= m.endSamples - 1200 &&
      m.gap > 1.5
    )
      break;
    if (m.gap > 100 || (!m.story && elapsed() > 160)) {
      failed = true;
      console.error("Narration stalled", {
        elapsed: elapsed(),
        rendered: m.story,
        section: m.current,
        gap: m.gap,
      });
      break;
    }
    if (!(await button("End call").isVisible()))
      throw Error("Call ended early");
    if (pause && !question && m.story >= 12) {
      await prompt("थोड़ा रुको।");
      question = elapsed();
      answer = m.other;
    } else if (
      (questionTest || !fiction) &&
      !question &&
      m.story >= (minutes === 1 ? 12 : 300)
    ) {
      question = elapsed();
      answer = m.other;
      await prompt(
        questionTest
          ? "थोड़ा रुको, शुरुआत में मीरा को बादल से क्या मिला था? बस एक वाक्य में बताओ।"
          : "थोड़ा रुको, ब्रह्मा और विष्णु के बीच विवाद क्यों हुआ था?",
      );
    } else if (
      question &&
      !resumed &&
      (pause
        ? elapsed() - question >= 5 && m.gap > 2
        : m.answerGap > 2.3 && m.other > answer + 1) &&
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
      m.sections.length < minutes
    ) {
      requestedRecovery = true;
      await prompt("जहाँ रुके थे वहीं से कहानी आगे सुनाओ।");
    }
  }
  if (job) {
    const sources = await api("sources", job);
    const rows = sources.map(([, s]) => JSON.parse(s));
    const text = rows
      .flatMap((x) => x.sources.map((s) => s.evidence))
      .join(" ")
      .toLowerCase();
    console.log(
      "evidence",
      JSON.stringify({
        sections: rows.length,
        hasSources: !!text,
        dispute: /dispute|quarrel|fight|battle|युद्ध|विवाद/.test(text),
        pillar: /pillar|column|स्तंभ|स्तम्भ/.test(text),
        limits: /endless|limit|top|bottom|base|अन्त|अंत|छोर/.test(text),
        worship: /worship|puja|pūj|venerat|पूज|अर्चन|उपासना/.test(text),
      }),
    );
    if (fiction) assert(!text);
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
    const {
      firstMs,
      ackMs,
      maxGapMs,
      ends,
      endSamples,
      offset,
      qCursor,
      rCursor,
      delegated,
      answered,
    } = window.metrics;
    return {
      firstMs,
      ackMs,
      maxGapMs,
      ends,
      endSamples,
      offset,
      qCursor,
      rCursor,
      delegated,
      answered,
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
    answerTurns: await page.evaluate(() => window.metrics.answerTurns),
    ...summary,
  });
  if (
    failed ||
    ((!fiction || pause || questionTest) &&
      (!resumed ||
        (!pause && !summary.answered) ||
        (questionTest &&
          (!summary.delegated ||
            (await page.evaluate(() => window.metrics.answerTurns)) !== 1)) ||
        !summary.rCursor ||
        summary.qCursor[0] !== summary.rCursor[0] ||
        Math.abs(summary.rCursor[1] - summary.qCursor[1]) > 12000)) ||
    summary.sections.length !== minutes ||
    summary.ends !== 1 ||
    summary.offset < summary.endSamples - 1200 ||
    requestedRecovery ||
    summary.story < minutes * 54 ||
    summary.story > minutes * 66 ||
    summary.unverified ||
    summary.verified < minutes ||
    summary.maxGapMs > 150 ||
    !Number.isFinite(summary.ackMs) ||
    summary.ackMs >= 2000 ||
    summary.firstMs >= 15000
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
    if (
      row &&
      row[5] === minutes &&
      (fiction ? /cloud|बादल|मीरा|meera/i : /शिव|shiva|linga/i).test(row[1])
    )
      await api("delete", job);
  }
  if (device) await api("revoke", device);
  await browser.close();
}
