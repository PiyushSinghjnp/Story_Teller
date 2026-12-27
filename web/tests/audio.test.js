import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
function device(rate = 48000) {
  let Duplex,
    events = [];
  const ctx = {
    sampleRate: rate,
    currentTime: 0,
    AudioWorkletProcessor: class {
      port = { postMessage: (d) => events.push(d) };
    },
    registerProcessor: (_, klass) => (Duplex = klass),
  };
  vm.runInNewContext(readFileSync("public/audio.js", "utf8"), ctx);
  const node = new Duplex();
  function send(data) {
    node.port.onmessage({ data });
  }
  send({ mute: false });
  function run(ms, fn = () => 0) {
    const samples = new Float32Array(Math.round((ms * rate) / 1000));
    for (let i = 0; i < samples.length; i += 128) {
      const y = samples.subarray(i, i + 128);
      const x = Float32Array.from(y, (_, k) => fn(i + k));
      node.process([[x]], [[y]]);
      ctx.currentTime += y.length / rate;
    }
    return samples;
  }
  return { node, events, send, run };
}
for (const rate of [44100, 48000]) {
  test("capture and playback clocks " + rate, () => {
    const { events, run, send } = device(rate);
    send({
      samples: Int16Array.from(
        { length: 24000 },
        (_, i) => 16000 * Math.sin((i * 2 * Math.PI * 440) / 24000),
      ),
      gen: 1,
      job: "a",
      section: 0,
    });
    const y = run(1000);
    assert.equal(events.filter((d) => d.mic).length, 50);
    assert.ok(
      Math.abs(y.filter((v, i) => v > 0 && y[i - 1] <= 0).length - 440) < 2,
    );
    assert.ok(y.every((v) => Math.abs(v) < 0.5));
    assert.ok(!events.some((d) => d.cut));
  });
}
test("echo, double talk and immediate gain", () => {
  const { events, run, send, node } = device();
  send({
    samples: Int16Array.from(
      { length: 48000 },
      (_, i) => 16000 * Math.sin(i * 0.12),
    ),
    gen: 1,
    job: "a",
    section: 0,
  });
  run(300, (i) => 0.2 * Math.sin(i * 0.06));
  assert.ok(events.some((d) => d.event === "echo"));
  assert.ok(!events.some((d) => d.cut));
  run(80, (i) => 0.04 * Math.sin(0.33 * i));
  assert.ok(node.gain < 0.25);
  run(200, (i) => 0.04 * Math.sin(0.33 * i));
  assert.ok(events.some((d) => d.cut));
  assert.equal(node.size, 0);
});
test("short noise recovers and mute discards partial input", () => {
  const { events, run, send, node } = device();
  send({ samples: new Int16Array(24000).fill(1200), gen: 2, section: 0 });
  run(75, (i) => 0.18 * Math.sin(i * 0.1));
  run(150);
  assert.ok(node.gain > 0.95);
  assert.ok(!events.some((d) => d.cut));
  send({ mute: true });
  let n = events.length;
  run(150, () => 0.6);
  assert.ok(!events.slice(n).some((d) => d.mic));
  send({ flush: true });
  assert.ok(run(100).every((x) => x === 0));
});
test("20 minute accelerated PCM fixture with question at 5 min, and separate fiction", () => {
  for (const minutes of [20, 1]) {
    const { events, send, run } = device(24000);
    send({ mute: true });
    let heard = 0;
    for (let n = 0; n < minutes; n++) {
      if (n === 5) {
        send({ flush: true });
        send({ samples: new Int16Array(24000), job: "", gen: 50 });
        run(1000);
        send({ flush: true });
      }
      send({
        samples: new Int16Array(1440000).fill(n + 1),
        job: "story",
        gen: n + 51,
        section: n,
      });
      const out = run(60000);
      assert.equal(out.at(-1), (n + 1) / 32768);
      heard += out.length;
    }
    assert.equal(heard, minutes * 60 * 24000);
    assert.equal(
      events.filter((d) => d.drained).length,
      minutes + (minutes > 5 ? 1 : 0),
    );
  }
});

// Use the real worklet clock, loop speaker output back into the next input
// blocks, and add a second independent near-end signal during playback.
function room(delay, overlap = false) {
  const { send, node, events, run } = device(48000);
  let seed = 123,
    smooth = 0;
  const samples = Int16Array.from({ length: 24000 }, () => {
    seed = (1664525 * seed + 1013904223) >>> 0;
    smooth = 0.76 * smooth + (seed / 2 ** 32 - 0.5) * 6900;
    return smooth;
  });
  send({ samples, gen: 7, job: "a", section: 0 });
  const past = new Float32Array(48000);
  for (let n = 0; n < 40; n++) {
    const y = run(20, (i) => {
      const t = n * 960 + i;
      return (
        0.55 * (past[t - delay] || 0) +
        0.11 * (past[t - delay - 84] || 0) +
        (overlap && n >= 23 ? 0.017 * Math.sin(0.078 * t) : 0)
      );
    });
    past.set(y, n * 960);
  }
  return { events, node };
}
test("off-grid loudspeaker echo with a second reflection", () => {
  for (const lag of [2787, 8322, 12003, 21309]) {
    const { events } = room(lag);
    assert.ok(!events.some((x) => x.cut), "false interruption at delay " + lag);
    assert.ok(events.some((x) => x.event === "echo"));
    const frames = events.filter((x) => x.mic).slice(-12);
    const rms = Math.sqrt(
      frames.reduce(
        (total, x) =>
          total +
          new Int16Array(x.mic).reduce((s, v) => s + (v / 32768) ** 2, 0),
        0,
      ) /
        (320 * frames.length),
    );
    assert.ok(rms < 0.004, "residual " + rms);
  }
});
test("preserve the beginning of soft speech over a louder speaker", () => {
  const { events } = room(2787, true);
  const first = new Int16Array(events.filter((x) => x.mic)[23].mic);
  let dot = 0;
  for (let i = 0; i < 320; i++)
    dot += (first[i] / 32768) * Math.sin(0.078 * (23 * 960 + i * 3 + 1));
  assert.ok(dot / 160 > 0.01, "first syllable lost");
  assert.equal(events.filter((x) => x.cut).length, 1);
  assert.equal(events.find((x) => x.cut).gen, 7);
});
test("a late packet cannot restart interrupted playback", () => {
  const { send, run, events } = device();
  const packet = {
    samples: new Int16Array(24000).fill(4000),
    gen: 31,
    job: "a",
    section: 0,
  };
  send(packet);
  run(180, (i) => 0.04 * Math.sin(i * 0.27));
  assert.ok(events.some((x) => x.cut));
  send(packet);
  assert.ok(run(40).every((v) => v === 0));
  assert.ok(run(900).every((v) => v === 0));
  send({ ...packet, gen: 32, job: "" });
  assert.ok(run(40).some((v) => v !== 0));
});

test("an early reply stays silent through a clause pause and second phrase", () => {
  const { send, run, events } = device();
  const speech = (i) => 0.11 * Math.sin(i * 0.071);
  send({
    samples: new Int16Array(96000).fill(1100),
    gen: 1,
    job: "a",
    section: 0,
  });
  run(200);
  run(220, speech);
  assert.equal(events.filter((x) => x.cut).length, 1);
  send({ flush: true });
  send({ samples: new Int16Array(24000).fill(1000), gen: 2 });
  assert.ok(run(540).every((v) => v === 0));
  assert.ok(run(320, speech).every((v) => v === 0));
  assert.ok(run(650).every((v) => v === 0));
  assert.ok(run(350).some((v) => v > 0));
  assert.equal(events.filter((x) => x.cut).length, 1);
});
test("live lead covers a 1100ms provider handoff without skipping input or samples", () => {
  const { send, run, events } = device(24000);
  const packet = (n, len) =>
    send({
      gen: n,
      section: n,
      job: "j",
      liveStory: true,
      stream: true,
      samples: new Int16Array(len).fill(2000),
    });
  packet(1, 48000);
  run(2000);
  const a = run(1100);
  packet(2, 24000);
  const b = run(600);
  assert.ok(a.every((x) => x > 0) && b.every((x) => x > 0));
  assert.ok(events.some((x) => x.section === 1 && x.played === 48000));
  assert.equal(events.filter((x) => x.mic).length, 185);
});

test("a flush reports the played generation and offset before clearing audio", () => {
  const { run, send, events } = device(24000);
  send({
    gen: 7,
    job: "j",
    section: 4,
    base: 720000,
    samples: new Int16Array(24000).fill(1000),
  });
  run(50);
  send({ flush: true });
  const at = events.filter((e) => e.played !== undefined).at(-1);
  assert.equal(at.gen, 7);
  assert.equal(at.base, 720000);
  assert.equal(at.played, 721200);
  assert.ok(run(100).every((x) => x === 0));
});
test("a drained acknowledgement still primes narration against late packets", () => {
  const { run, send, events } = device(24000);
  send({
    gen: 0,
    job: "",
    stream: true,
    samples: new Int16Array(4800).fill(1000),
  });
  run(600);
  const story = { gen: 1, job: "j", stream: true, liveStory: true, section: 0 };
  send({ ...story, samples: new Int16Array(7200).fill(2000) });
  run(1000);
  send({ ...story, samples: new Int16Array(24000).fill(2000) });
  const played = run(1200);
  assert.ok(played.slice(4000).every((x) => x > 0));
  assert.equal(events.filter((x) => x.drained).length, 1);
});
test("a small underrun does not reapply the entire startup delay", () => {
  const { run, send } = device(24000);
  const push = (gen) =>
    send({
      samples: new Int16Array(24000).fill(1100),
      gen,
      job: "story",
      section: gen,
      stream: true,
      liveStory: true,
    });
  push(1);
  run(3100);
  push(2);
  assert.ok(run(140).some((v) => v > 0));
});
test("quiet breathing spaces replenish the lead across four provider boundaries", () => {
  const { run, send, node, events } = device(24000);
  for (let section = 0; section < 5; section++) {
    for (let n = 0; n < 20; n++) {
      const samples = new Int16Array(24000).fill(2200);
      samples.fill(0, 21600);
      send({
        samples,
        gen: section,
        job: "story",
        section,
        stream: true,
        liveStory: true,
      });
      run(1000);
    }
    run(850);
    assert.ok(node.size > 0);
  }
  assert.ok(!events.some((e) => e.drained));
  assert.equal(events.filter((e) => e.mic).length, 5212);
});
