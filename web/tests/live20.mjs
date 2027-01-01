import { chromium } from "@playwright/test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
assert.equal(process.env.KATHA_LIVE_CHECK, "yes");
const supplied = process.argv.includes("--read-test-document");
if (supplied)
  assert(
    process.env.KATHA_TEST_DOCUMENT,
    "Provide an authorized Hindi test text for the 20-minute best-effort reading",
  );
const retryStory = process.argv.includes("--retry-researched");
const savedResearch = retryStory || process.argv.includes("--saved-researched");
const savedStory = savedResearch || process.argv.includes("--saved-fiction");
const four = process.argv.includes("--four");
const biography = process.argv.includes("--true-story");
if (savedStory)
  assert(
    process.env.KATHA_TEST_JOB && !supplied,
    "Set KATHA_TEST_JOB to a fresh test recording in an isolated profile",
  );
const longFiction =
  (savedStory && !savedResearch) || process.argv.includes("--long-fiction");
const uninterrupted =
  supplied ||
  longFiction ||
  savedResearch ||
  four ||
  biography ||
  process.argv.includes("--uninterrupted");
const spoken = process.argv.includes("--spoken");
const pause = spoken || process.argv.includes("--pause");
if (spoken)
  assert(
    process.env.KATHA_PAUSE_WAV && process.env.KATHA_RESUME_WAV,
    "Provide spoken pause and resume WAV files",
  );
const ten = process.argv.includes("--ten");
const questionTest = ten || process.argv.includes("--question");
assert(!(questionTest && pause));
assert(!(uninterrupted && (questionTest || pause)));
const fiction =
  longFiction || questionTest || pause || process.argv.includes("--fiction");
assert(!(four && (supplied || fiction || biography)));
const minutes = four
  ? 4
  : supplied || longFiction
    ? 20
    : ten
      ? 10
      : fiction
        ? 1
        : 20;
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
let previouslyRecorded = 0;
const button = (name) => page.getByRole("button", { name, exact: true });
// Feed a real utterance through the same capture node used by the browser.
// Never send a synthetic transcript or inject a provider tool event.
const speak = async (resume) => {
  const path = resume
    ? process.env.KATHA_RESUME_WAV
    : process.env.KATHA_PAUSE_WAV;
  await page.evaluate(
    async ({ bytes, resume }) => {
      const m = window.metrics;
      const ctx = window.silent;
      const src = ctx.createBufferSource();
      src.buffer = await ctx.decodeAudioData(
        Uint8Array.from(atob(bytes), (c) => c.charCodeAt(0)).buffer,
      );
      src.connect(window.micDest);
      if (resume) {
        m.stopMs = Math.round(m.last - m.question);
        m.qCursor = [m.section, m.played];
        m.resume = performance.now();
      } else {
        m.question = performance.now();
        m.beforePause = m.story;
        m.commandMs = Math.round(src.buffer.duration * 1000);
      }
      src.start();
    },
    { bytes: readFileSync(path).toString("base64"), resume },
  );
};
const prompt = async (text) => {
  await button("Keyboard").click({ timeout: 4000 });
  await page.getByLabel("Message", { exact: true }).fill(text);
  if (supplied) {
    await page.getByText("Use my own text").click();
    await page
      .getByLabel("Story text", { exact: true })
      .fill(readFileSync(process.env.KATHA_TEST_DOCUMENT, "utf8"));
    await page.getByRole("checkbox", { name: /word for/ }).check();
    await page.getByRole("checkbox", { name: /I accept/ }).check();
  }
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
        discontinuities: 0,
        unsolicitedAudio: 0,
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
        window.micDest = dest;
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
            if (d.error || d.notice) {
              const detail = String(d.error || d.notice).slice(0, 105);
              log(detail);
              if (!m.ready) m.connectionNotice = detail;
            }
            if (d.job) m.job = d.job;
            if (d.job && d.state === "Preparing" && d.flush)
              m.accepted ??= performance.now();
            if (d.starts?.length) {
              m.playbackStarts = d.starts.length;
              m.durationSeconds = d.durationSeconds;
              m.sectionEnd = {};
              m.base = d.base || 0;
            }
            if (d.storyEnded) m.drained = (m.drained || 0) + 1;
            if (d.state === "Paused" && !m.question) m.unexpectedPause = true;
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
                if (!m.pcm) {
                  m.verifiedBeforeFirst = m.verified;
                  log("first story PCM");
                }
                if (m.sectionEnd) {
                  const expected = m.sectionEnd[d.section] ?? m.base;
                  if (d.base !== expected) m.discontinuities++;
                  m.sectionEnd[d.section] = expected + atob(d.pcm).length / 2;
                  m.base = 0;
                  if (d.section === minutes - 1)
                    m.endSamples = m.sectionEnd[d.section];
                }
                m.pcm += atob(d.pcm).length / 48000;
              } else if (m.pcm && !m.question && !m.drained) {
                m.unsolicitedAudio++;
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
  const port = Number(process.env.KATHA_PORT || 9147);
  assert(Number.isInteger(port) && port > 0 && port <= 65535);
  await page.goto(
    process.env.KATHA_PORT
      ? "http://localhost:" + port
      : "http://localhost:9147",
  );
  await page.waitForFunction(
    () =>
      document.querySelector("button[aria-label=Settings]")?.disabled === false,
  );
  const p = await api("state");
  device = p.device;
  console.log(p.voice, p.writer, p.limit, p.precise, p.continuous);
  if (uninterrupted) assert(p.continuous, "Choose Continuous playback");
  assert(
    p.google &&
      ((savedStory && !retryStory) || p.nvidia) &&
      p.limit >= minutes &&
      !p.precise,
  );
  const initial = await api("history");
  const before = new Set(initial.map((x) => x[0]));
  if (savedStory) {
    const row = initial.find((x) => x[0] === process.env.KATHA_TEST_JOB);
    assert(
      row &&
        row[2] === (retryStory ? "failed" : "ready") &&
        row[3] === 0 &&
        row[4] === 0 &&
        row[5] === minutes &&
        row[8] === (retryStory ? 0 : minutes) &&
        row[11]?.continuous &&
        row[11].recorded >= 0 &&
        row[11].recorded < minutes,
      "Expected an unplayed Continuous story of the selected duration",
    );
    assert.equal(
      initial.filter((x) => x[1] === row[1]).length,
      1,
      "Use an isolated, uniquely titled test story",
    );
    job = row[0];
    previouslyRecorded = row[11].recorded;
    await button("History").click();
    const story = page.getByRole("article").filter({
      has: page.getByRole("heading", { name: row[1], exact: true }),
    });
    await page.evaluate(() => {
      window.metrics.request = performance.now();
    });
    if (retryStory) {
      await story
        .getByRole("button", { name: "Retry writing", exact: true })
        .click();
    }
    await story
      .getByRole("button", {
        name: retryStory
          ? /^(Resume preparation|Prepare audio)$/
          : previouslyRecorded
            ? "Resume recording"
            : "Prepare audio",
        exact: true,
      })
      .click();
  } else {
    await button("Start Live Voice Call").click();
  }
  try {
    await page.waitForFunction(() => window.metrics.ready > 0, null, {
      timeout: 30000,
    });
  } catch (error) {
    const reason = await page.evaluate(() => window.metrics.connectionNotice);
    if (reason) throw Error("Voice setup failed: " + reason, { cause: error });
    throw error;
  }
  started = performance.now();
  if (!savedStory)
    await prompt(
      four
        ? "मुझे शिव पुराण के अनुसार शिवलिंग की उत्पत्ति की पूरी कहानी चार मिनट में हिंदी में सुनाओ, ऑडियोबुक की तरह।"
        : biography
          ? "मुझे बीस मिनट की एक प्रेरणादायक सच्ची कहानी हिंदी में सुनाओ। एक वास्तविक व्यक्ति की जीवनी पर आधारित हो।"
          : supplied
            ? "मेरा संलग्न दस्तावेज़ हिंदी में बीस मिनट में ज्यों का त्यों पढ़कर सुनाओ।"
            : longFiction
              ? "मुझे बीस मिनट की एक मौलिक रोमांचक कहानी हिंदी में सुनाओ। मीरा पहाड़ पर बादलों के बीच एक बंद डाकघर की खिड़की खुली देखती है। रहस्य धीरे धीरे खुले और कहानी का पूरा अंत हो।"
              : ten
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
  const prepareBudget = p.continuous ? minutes * 130 + 480 : 160;
  while (elapsed() < minutes * 70 + prepareBudget) {
    await page.waitForTimeout(250);
    const m = await page.evaluate(() => ({
      ...window.metrics,
      events: window.metrics.events.splice(0),
      answerGap: (performance.now() - window.metrics.lastAnswer) / 1000,
      gap: (performance.now() - window.metrics.last) / 1000,
    }));
    if (savedStory && m.job)
      assert.equal(m.job, job, "History opened a different story");
    if (!savedStory && m.job && !before.has(m.job)) job = m.job;
    if (m.events.length) console.log(JSON.stringify(m.events));
    if (elapsed() - lastReport >= 15 || m.events.length) {
      const row = job && (await api("history")).find((x) => x[0] === job);
      if (row?.[2] === "failed")
        throw Error("Story preparation failed: " + (row[6] || "unknown cause"));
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
      (!p.continuous || m.drained === 1) &&
      m.endSamples &&
      m.current === minutes - 1 &&
      m.offset >= m.endSamples - 1200 &&
      m.gap > 1.5
    )
      break;
    if (
      m.unexpectedPause ||
      m.gap > 100 ||
      (!m.story && elapsed() > prepareBudget)
    ) {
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
      if (spoken) await speak(false);
      else await prompt("थोड़ा रुको।");
      question = elapsed();
      answer = m.other;
    } else if (
      !uninterrupted &&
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
      if (spoken) await speak(true);
      else await prompt("Okay, अब जहाँ रुके थे वहीं से continue करो।");
    } else if (
      !uninterrupted &&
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
      .flatMap((x) => (x.sources ?? []).map((s) => s.evidence))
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
    if (supplied) {
      const recovered = rows.map((r) => r.sources[0].evidence).join("");
      assert(
        recovered ===
          readFileSync(process.env.KATHA_TEST_DOCUMENT, "utf8").trim(),
        "Reading does not match supplied test text",
      );
    }
    if (fiction) assert(!text);
    if (!failed && !fiction && !supplied) {
      assert.equal(rows.length, minutes);
      for (const row of rows) {
        assert(row.claims?.length > 0, "Missing story references");
        for (const claim of row.claims) {
          const source = row.sources[claim.sourceIndex];
          assert(
            claim.passage &&
              source?.evidence.replace(/\s+/g, " ").includes(claim.passage),
            "Invalid passage",
          );
        }
      }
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
      stopMs: window.metrics.stopMs,
      commandMs: window.metrics.commandMs,
      verifiedBeforeFirst: window.metrics.verifiedBeforeFirst,
      drained: window.metrics.drained,
      playbackStarts: window.metrics.playbackStarts,
      durationSeconds: window.metrics.durationSeconds,
      discontinuities: window.metrics.discontinuities,
      unsolicitedAudio: window.metrics.unsolicitedAudio,
      unexpectedPause: window.metrics.unexpectedPause,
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
  const saved = (await api("history")).find((x) => x[0] === job);
  console.log("end", elapsed(), {
    previouslyRecorded,
    savedSection: saved?.[3],
    savedOffset: saved?.[4],
    question,
    resumed,
    requestedRecovery,
    answerTurns: await page.evaluate(() => window.metrics.answerTurns),
    ...summary,
  });
  const issues = [];
  const check = (ok, message) => {
    if (!ok) issues.push(message);
  };
  check(!failed, "Provider or playback stalled");
  if (p.continuous) {
    check(
      summary.playbackStarts === minutes &&
        summary.verifiedBeforeFirst + previouslyRecorded === minutes &&
        (!savedStory || saved?.[11]?.recorded === minutes),
      "Playback started before the full recording was verified",
    );
    check(
      summary.drained === 1 && !summary.unexpectedPause,
      "Unexpected pause or missing final playback acknowledgement",
    );
    check(
      !summary.underrun && !summary.overrun,
      "Audio buffer exhausted or overfilled",
    );
    check(!summary.discontinuities, "A packet skipped or repeated samples");
    check(
      !summary.unsolicitedAudio,
      "An unsolicited reply interrupted playback",
    );
    check(
      saved?.[3] === minutes - 1 &&
        Math.abs(saved?.[4] - summary.endSamples) <= 1,
      "Saved position missed the final sample",
    );
    if (uninterrupted) {
      check(
        Math.abs(summary.story - summary.durationSeconds) < 0.04,
        "Rendered duration differs from the prepared recording",
      );
    }
  }
  if (!uninterrupted && (!fiction || pause || questionTest)) {
    check(
      resumed && (pause || summary.answered),
      "No resume or missing answer",
    );
    if (questionTest)
      check(
        summary.delegated &&
          (await page.evaluate(() => window.metrics.answerTurns)) === 1,
        "Expected one answer based on heard material",
      );
    check(
      summary.rCursor &&
        summary.qCursor &&
        summary.qCursor[0] === summary.rCursor[0] &&
        Math.abs(summary.rCursor[1] - summary.qCursor[1]) <= 12000,
      "Resume missed the interruption position",
    );
  }
  if (spoken)
    check(
      Number.isFinite(summary.stopMs) &&
        summary.stopMs <= summary.commandMs + 3000,
      "Spoken pause was missed or too slow",
    );
  check(
    summary.sections.length === minutes &&
      summary.sections.every((n, i) => n === i),
    "Sections are missing or out of order",
  );
  check(
    summary.ends === 1 && summary.offset >= summary.endSamples - 1200,
    "Playback did not reach exactly one ending",
  );
  check(!requestedRecovery, "A manual continuation was needed");
  check(
    summary.story >= minutes * 54 && summary.story <= minutes * 66,
    "Duration missed the ten percent tolerance",
  );
  check(
    !summary.unverified && summary.verified + previouslyRecorded >= minutes,
    "Transcript verification failed",
  );
  check(summary.maxGapMs <= 150, "Playback gap exceeded 150 ms");
  if (savedStory) {
    check(
      !summary.other,
      "Unrequested conversational audio during a saved recording",
    );
    check(
      (await api("history")).every((row) => before.has(row[0])),
      "A saved story was submitted again",
    );
  } else
    check(
      Number.isFinite(summary.ackMs) && summary.ackMs < 2000,
      "Spoken acknowledgement missed the two-second target",
    );
  if (!p.continuous)
    check(
      summary.firstMs < 15000,
      "First narration missed the fifteen-second target",
    );
  if (issues.length) {
    console.error("Live checks failed", issues);
    process.exitCode = 1;
  }
} finally {
  if (await button("End call").isVisible()) await button("End call").click();
  await page.waitForTimeout(750);
  if (job && !savedStory && !four && !biography) {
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
