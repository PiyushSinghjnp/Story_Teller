import { chromium } from "@playwright/test";
import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";
assert.equal(process.env.KATHA_LIVE_CHECK, "yes");
const prepared = process.argv.includes("--prepared");
const startupOnly = process.argv.includes("--startup");
const minutes = startupOnly || process.argv.includes("--short") ? 4 : 15;
assert(!prepared || minutes === 15);
const clips = JSON.parse(
  execFileSync(
    "pwsh.exe",
    [
      "-NoProfile",
      "-Command",
      `
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Speech
$s=[System.Speech.Synthesis.SpeechSynthesizer]::new()
$s.SelectVoice('Microsoft David Desktop')
$voices=foreach($q in @(
'${prepared ? "Resume my saved Hindi story now. Narrate slowly from the script." : "Tell a " + (minutes === 4 ? "four" : "fifteen") + " minute original Hindi story about Meera finding a hidden lake."}',
'Wait, I have a question. Who is Meera and what is she looking for? Answer briefly in Hindi without spoilers.',
'Okay, now resume the same story in Hindi from where we stopped.',
'Please continue the same story from the next unfinished part in Hindi.')){
 $b=[System.IO.MemoryStream]::new()
 $s.SetOutputToWaveStream($b)
 $s.Speak($q)
 $s.SetOutputToNull()
 [Convert]::ToBase64String($b.ToArray())
 $b.Dispose()
}
$s.Dispose()
$voices|ConvertTo-Json -Compress
`,
    ],
    { encoding: "utf8", maxBuffer: 4000000, windowsHide: true },
  ),
);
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
try {
  await page.addInitScript((minutes) => {
    const m = (window.metrics = {
      ready: 0,
      closed: 0,
      story: 0,
      other: 0,
      sections: [],
      verified: {},
      underrun: 0,
      overrun: 0,
      events: [],
      pcm: 0,
      frames: 0,
      drained: false,
      said: [],
      cuts: 0,
    });
    const now = () => Math.round(performance.now() - (m.start || 0));
    const log = (...event) => m.events.push([now(), ...event]);
    navigator.mediaDevices.getUserMedia = async () => {
      const c = new AudioContext();
      await c.resume();
      const dest = c.createMediaStreamDestination();
      const quiet = c.createConstantSource();
      quiet.offset.value = 0;
      quiet.connect(dest);
      quiet.start();
      window.inject = async (index, wav) => {
        const buf = await c.decodeAudioData(
          Uint8Array.from(atob(wav), (x) => x.charCodeAt(0)).buffer,
        );
        const samples = buf.getChannelData(0);
        let start = samples.findIndex((x) => Math.abs(x) > 0.006);
        if (start < 0) throw Error("Silent fixture");
        const src = c.createBufferSource();
        src.buffer = buf;
        src.connect(dest);
        const offset = Math.max(0, start / buf.sampleRate - 0.025);
        if (index === 0) {
          let end = samples.length - 1;
          while (end > start && Math.abs(samples[end]) <= 0.006) end--;
          m.requestOnset = now() + 25;
          m.requestEnd =
            now() + Math.round(1000 * (end / buf.sampleRate - offset));
        }
        if (index === 1) {
          m.q = now() + 25;
          m.questionEnds = now() + Math.round((buf.duration - offset) * 1000);
          m.qCursor = [m.section, m.played];
          m.answerStart = m.other;
        }
        if (index === 2) m.resume = now();
        src.start(0, offset);
        log("spoken", index);
        m.said.push(index);
      };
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
            this.send(JSON.stringify({ captions: true }));
          }
          if (d.notice || d.error)
            log(String(d.error || d.notice).slice(0, 110));
          if (d.job) m.job = d.job;
          if (d.job && d.flush && d.state === "Preparing") m.accepted ??= now();
          if (d.startSection === 0) m.scriptReady ??= now();
          if (
            d.caption &&
            m.q &&
            !m.resume &&
            /मीरा|meera|mira/i.test(d.caption)
          )
            m.named = true;
          if (d.caption && m.q && !m.resume && /झील|lake/i.test(d.caption))
            m.lake = true;
          if (d.verified !== undefined) {
            m.verified[d.section] = d.verified;
            log("verified", d.section, d.verified);
            if (d.section === minutes - 1) m.endSamples = d.samples;
          }
          if (d.delegated !== undefined) log("delegation", d.delegated);
          if (d.pcm) {
            if (d.job) {
              m.lastPacket = now();
              if (!m.pcm) {
                m.firstPcm = now();
                log("first story PCM");
              }
              m.pcm += atob(d.pcm).length / 48000;
            } else if (!m.ack) {
              m.ack = now();
              log("first conversation PCM");
            }
          }
        });
      }
      send(v) {
        if (typeof v !== "string") m.frames++;
        else {
          const d = JSON.parse(v);
          if (d.cut) {
            if (m.q && !m.resume) {
              m.cuts++;
              m.cutMs ??= now() - m.q;
            }
            log("local cut", now() - m.q);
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
          key = "",
          base = 0;
        const post = this.port.postMessage.bind(this.port);
        this.port.postMessage = (d, ...args) => {
          if (d.base) base = d.base;
          return post(d, ...args);
        };
        this.port.addEventListener("message", ({ data: d }) => {
          if (d.drained) m.drained = true;
          if (d.played === undefined) return;
          const k = d.job + "/" + d.section;
          if (key !== k || d.played < prev || base) prev = base;
          base = 0;
          const delta = Math.max(0, d.played - prev) / 24000;
          prev = d.played;
          key = k;
          if (!delta) return;
          m.drained = false;
          m.lastAudio = now();
          if (d.job) {
            if (m.lastRender !== undefined && (!m.q || m.resumed)) {
              const gap = Math.max(
                0,
                Math.round((d.time - m.lastRender - delta) * 1000),
              );
              m.maxGapMs = Math.max(m.maxGapMs ?? 0, gap);
              if (gap > 150) log("render gap ms", gap);
            }
            m.lastRender = d.time;
            if (!m.sections.includes(d.section)) {
              m.sections.push(d.section);
              log("playing", d.section);
            }
            if (m.resume && !m.resumed) {
              m.resumed = now();
              m.rCursor = [d.section, Math.round(d.played - delta * 24000)];
              log("resumed", m.rCursor);
            }
            if (!m.story) {
              m.startup = {
                fromOnset: now() - m.requestOnset,
                fromSpeechEnd: now() - m.requestEnd,
                acceptAfterSpeech: m.accepted - m.requestEnd,
                writing: m.scriptReady - m.accepted,
                voice: m.firstPcm - m.scriptReady,
                buffer: now() - m.firstPcm,
              };
              log("first render report ms", m.startup);
            }
            m.story += delta;
            m.last = now();
            m.current = d.section;
            m.offset = d.played;
          } else {
            m.other += delta;
            if (m.q && !m.resume) {
              m.firstAnswer ??= now() - Math.round(delta * 1000);
              m.answer = now();
            }
          }
        });
        this.port.start();
      }
    };
  }, minutes);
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
  if (prepared) {
    const [latest] = await api("history");
    assert(
      latest?.[1] === "[Live audio test] Meera and the hidden lake" &&
        latest[8] === 15 &&
        latest[2] === "ready",
    );
    job = latest[0];
    await page.getByRole("button", { name: /Resume.*Live audio test/ }).click();
  } else await button("Start Live Voice Call").click();
  await page.waitForFunction(() => window.metrics.ready > 0, null, {
    timeout: 30000,
  });
  started = performance.now();
  const say = (i) =>
    page.evaluate(([i, w]) => window.inject(i, w), [i, clips[i]]);
  await page.waitForTimeout(600);
  await say(0);
  let lastReport = -30,
    lastAttempt = 0,
    recoveries = 0,
    row;
  const elapsed = () => Math.floor((performance.now() - started) / 1000);
  while (elapsed() < 1350) {
    await page.waitForTimeout(250);
    const m = await page.evaluate(() => ({
      ...window.metrics,
      events: window.metrics.events.splice(0),
      now: performance.now() - window.metrics.start,
    }));
    if (m.job && !before.has(m.job)) {
      if (prepared) throw Error("Unexpected new story");
      job = m.job;
    }
    if (m.events.length) console.log(JSON.stringify(m.events));
    if (elapsed() - lastReport >= 30 || m.events.length) {
      row = job && (await api("history")).find((x) => x[0] === job);
      console.log(
        JSON.stringify({
          s: elapsed(),
          story: Math.round(m.story),
          other: Math.round(m.other),
          status: row?.[2],
          error: row?.[6],
          parts: row?.[8],
        }),
      );
      lastReport = elapsed();
      if (row && row[5] !== minutes) throw Error("Incorrect duration");
    }
    if (!(await button("End call").isVisible()))
      throw Error("Call ended early");
    if (!job && elapsed() > 65) throw Error("No job");
    if (startupOnly && m.current === 1 && m.offset >= 24000) break;
    if (startupOnly && elapsed() > 90) throw Error("Opening timed out");
    const gap = m.now - (m.lastAudio || 0);
    if (row?.[2] === "failed" && (!row[8] || (gap > 12000 && !m.q)))
      throw Error("Writer stopped");
    if (
      !m.q &&
      m.story > 0 &&
      m.now - m.last < 140 &&
      (m.story >= minutes * 30 ||
        (m.current === Math.floor((minutes - 1) / 2) && m.offset > 12 * 24000))
    ) {
      await say(1);
      lastAttempt = elapsed();
    } else if (
      m.q &&
      !m.resume &&
      ((m.answer && m.other > m.answerStart + 1 && gap > 2300) ||
        m.now - m.q > 55000)
    ) {
      await say(2);
      lastAttempt = elapsed();
    } else if (
      m.endSamples &&
      m.current === minutes - 1 &&
      m.offset >= m.endSamples - 1200 &&
      gap > 1500
    ) {
      break;
    } else if (
      job &&
      gap > 15500 &&
      m.now - (m.lastPacket ?? 0) > 15500 &&
      m.sections.length > 0 &&
      elapsed() - lastAttempt > 25 &&
      (!m.q || m.resume) &&
      row?.[8] > m.sections.length &&
      recoveries < 3
    ) {
      await say(3);
      recoveries++;
      lastAttempt = elapsed();
    } else if (gap > 75000) throw Error("Narration stalled");
  }
  const summary = await page.evaluate(() => {
    const { job, ...stats } = window.metrics;
    return stats;
  });
  console.log("end", elapsed(), JSON.stringify({ ...summary, recoveries }));
  if (startupOnly) {
    assert(summary.startup?.fromOnset > 0 && summary.startup.fromSpeechEnd > 0);
    assert(summary.verified[0] && summary.current === 1);
    assert(
      summary.startup.fromOnset < 15000,
      "Startup exceeded 15 s from onset",
    );
    assert(
      summary.maxGapMs <= 150 && !summary.underrun,
      "Startup buffering gap",
    );
  } else if (
    !summary.resumed ||
    summary.cuts !== 1 ||
    !summary.firstAnswer ||
    summary.firstAnswer < summary.questionEnds ||
    summary.maxGapMs > 150 ||
    summary.cutMs >= 200 ||
    summary.qCursor?.[0] !== summary.rCursor?.[0] ||
    Math.abs(summary.qCursor?.[1] - summary.rCursor?.[1]) > 12000 ||
    summary.offset < summary.endSamples - 1200 ||
    Object.keys(summary.verified).length !== minutes ||
    !summary.answer ||
    summary.sections.length !== minutes ||
    !summary.endSamples ||
    summary.story < minutes * 54 ||
    summary.story > minutes * 66 ||
    Object.values(summary.verified).some((v) => !v) ||
    recoveries
  )
    process.exitCode = 1;
  if (prepared && summary.endSamples && summary.sections.length === 15)
    await api("delete", job);
} finally {
  if (await button("End call").isVisible()) await button("End call").click();
  await page.waitForTimeout(750);
  if (job && !prepared) {
    const row = (await api("history")).find((x) => x[0] === job);
    if (row && row[5] === minutes && /मीरा|meera|mira|lake|झील/i.test(row[1]))
      await api("delete", job);
  }
  if (device) await api("revoke", device);
  await browser.close();
}
