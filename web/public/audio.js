// Both sides of the device clock run here. React never schedules samples.
class Duplex extends AudioWorkletProcessor {
  constructor() {
    super();
    this.floorFrames = 0;
    this.pauseBudget = 0;
    this.quietFrames = 0;
    this.gain = 1;
    this.muted = true;
    this.q = [];
    this.story = null;
    this.lastSeq = 0;
    this.size = 0;
    this.pos = 0;
    this.ref = new Float32Array(8192);
    this.low = new Float32Array(8192);
    this.clean = new Float32Array(320);
    this.coarse = new Float32Array(80);
    this.nextEcho = 0;
    this.rejected = -1;
    this.gap = 0;
    this.wait = 0;
    this.tail = 0;
    this.ri = 0;
    this.floor = 0.002;
    this.reset();
    this.port.onmessage = ({ data: d }) => {
      if (d.resetSequence) {
        this.rejected = -1;
        this.lastSeq = 0;
        this.clear();
      }
      if (d.flush) {
        this.report();
        this.clear();
        if (Number.isInteger(d.minGen))
          this.rejected = Math.max(this.rejected, d.minGen - 1);
      }
      if (d.turnEnd && d.seq === this.lastSeq) {
        this.replyOpen = false;
        if (this.story && !this.q.length) this.resumeStory();
      }
      if (d.route) {
        this.ref.fill(0);
        this.low.fill(0);
        this.tail = 0;
        this.near = 0;
        this.floor = 0.002;
        this.echoCandidate = undefined;
      }
      if (d.mute !== undefined) {
        this.muted = d.mute;
        this.ref.fill(0);
        this.low.fill(0);
        this.tail = 0;
        this.echo = false;
        this.echoCandidate = undefined;
        this.floorFrames = 0;
        this.reset();
      }
      if (d.samples?.length) {
        if (
          d.gen <= this.rejected ||
          (d.seq !== undefined && d.seq <= this.lastSeq)
        )
          return;
        if (d.seq !== undefined) this.lastSeq = d.seq;
        // Build one key per packet instead of allocating on every audio sample.
        d.key = d.gen + "/" + d.job + "/" + d.section;
        if (this.size + d.samples.length > 24000 * 125) {
          this.port.postMessage({ event: "overrun" });
          return;
        }
        // A reply has its own sample clock. Save narration only for an
        // uninterrupted handoff. An explicit cut invalidates both lanes.
        if (d.liveReply) this.replyOpen = true;
        if (!d.job && this.q[0]?.job) {
          this.report();
          this.story = {
            q: this.q,
            pos: this.pos,
            key: this.key,
            gen: this.gen,
            job: this.job,
            section: this.section,
            base: this.base,
            played: this.played,
            wait: this.wait,
            stream: this.stream,
            continuous: this.continuous,
          };
          this.q = [];
          this.key = "";
          this.pos = this.wait = 0;
        }
        if (d.job && (this.replyOpen || (this.q.length && !this.q[0].job))) {
          this.story ??= { q: [], pos: 0, key: "", wait: 0 };
          this.story.q.push(d);
          this.size += d.samples.length;
          return;
        }
        if (!this.q.length && d.stream)
          this.wait = Math.ceil(
            sampleRate *
              (d.liveStory && !this.job && !d.base && !this.gap
                ? 1.15
                : this.gap > 0
                  ? 0.075
                  : 0.05),
          );
        this.gap = 0;
        this.q.push(d);
        this.size += d.samples.length;
      }
    };
  }
  reset() {
    this.clean.fill(0);
    this.coarse.fill(0);
    this.input = new Int16Array(320);
    this.i = 0;
    this.phase = 0;
    this.sum = 0;
    this.refsum = 0;
    this.near = 0;
  }
  resumeStory() {
    Object.assign(this, this.story);
    this.story = null;
    this.port.postMessage({ replyDrained: true });
  }
  clear() {
    this.replyOpen = false;
    this.q = [];
    this.story = null;
    this.size = 0;
    this.pos = 0;
    this.gain = 1;
    this.wait = 0;
    this.gap = 0;
    this.pauseBudget = 0;
    this.quietFrames = 0;
    this.active = false;
    this.key = "";
    this.job = "";
    this.continuous = false;
    this.near = 0;
  }
  // Match 4-sample box-filtered waveforms first, then refine at 16 kHz.
  // The 512 ms speaker history also covers delayed echo after queue drain.
  matchEcho() {
    const ref = this.ref,
      start = this.ri - 320;
    const low = this.low;
    let micPower = 0;
    for (let i = 0; i < 320; i += 4) {
      const x =
        this.clean[i] +
        this.clean[i + 1] +
        this.clean[i + 2] +
        this.clean[i + 3];
      this.coarse[i >> 2] = x;
      micPower += x * x;
    }
    let best = 0,
      delay = 0;
    for (let lag = 0; lag <= 7520; lag += 4) {
      let dot = 0,
        power = 0;
      for (let j = 0; j < 80; j += 2) {
        const r = low[(start - lag + 4 * j + 3) & 8191];
        dot += this.coarse[j] * r;
        power += r * r;
      }
      const score = (dot * dot) / (power + 1e-8);
      if (score > best) {
        best = score;
        delay = lag;
      }
    }
    if (best < micPower * 0.048) return false;
    let gain = 0,
      peak = 0,
      aligned = 0;
    for (let lag = Math.max(0, delay - 5); lag <= delay + 5; lag++) {
      let dot = 0,
        power = 0;
      for (let j = 0; j < 320; j++) {
        const r = ref[(start - lag + j) & 8191];
        dot += this.clean[j] * r;
        power += r * r;
      }
      const g = dot / (power + 1e-9);
      if (dot * g > peak && Math.abs(g) < 2.5) {
        peak = dot * g;
        gain = g;
        aligned = lag;
      }
    }
    if (peak < this.energy * 0.29) return false;
    // Across hundreds of candidate delays two unrelated vowels can align
    // briefly. For ambiguous matches require a stable delay on the next frame.
    const previous = this.echoCandidate;
    this.echoCandidate = { delay: aligned, at: this.ri };
    if (
      peak < this.energy * 0.53 &&
      (!previous ||
        this.ri - previous.at > 640 ||
        Math.abs(previous.delay - aligned) > 24)
    )
      return false;
    // Subtract the matched speaker component only. Keep simultaneous speech.
    for (let i = 0; i < 320; i++)
      this.clean[i] -= gain * ref[(start - aligned + i) & 8191];
    let residual = 0;
    for (let i = 0; i < 320; i++) residual += this.clean[i] ** 2;
    if (residual > 1e-5) {
      // A nearby second path handles fractional delays and early reflections.
      let second = 0,
        extra = 0,
        level = 0;
      for (let lag = Math.max(0, aligned - 6); lag <= aligned + 96; lag++) {
        let dot = 0,
          power = 0;
        for (let i = 0; i < 320; i += 2) {
          const r = ref[(start - lag + i) & 8191];
          dot += this.clean[i] * r;
          power += r * r;
        }
        const g = dot / (power + 1e-9);
        if (dot * g > second && Math.abs(g) < 1.5) {
          second = dot * g;
          extra = lag;
          level = g;
        }
      }
      if (second > 0.09 * residual) {
        for (let i = 0; i < 320; i++)
          this.clean[i] -= level * ref[(start - extra + i) & 8191];
      }
    }
    return true;
  }
  frame() {
    let power = 0;
    for (let i = 0; i < 320; i++) {
      const x = this.input[i] / 32768;
      this.clean[i] = x;
      power += x * x;
    }
    this.energy = power;
    const echo = power > 0.00032 && this.tail > 0 && this.matchEcho();
    this.tail = Math.max(0, this.tail - 1);
    if (echo && !this.echo && currentTime >= this.nextEcho) {
      this.port.postMessage({ event: "echo" });
      this.nextEcho = currentTime + 2;
    }
    this.echo = echo;
    let residual = 0;
    for (let i = 0; i < 320; i++) residual += this.clean[i] ** 2;
    const rms = Math.sqrt(residual / 320);
    // Only gate very small correlated tails. Preserve the residual on double talk.
    const quiet =
      echo && (rms < 0.0025 || (rms < 0.004 && residual < power * 0.008));
    if (echo)
      for (let i = 0; i < 320; i++)
        this.input[i] = quiet
          ? 0
          : Math.round(
              Math.max(-32768, Math.min(32767, this.clean[i] * 32768)),
            );
    const speech = !quiet && rms > Math.max(0.0035, this.floor * 2.35);
    if (!speech && !echo)
      this.floor = 0.96 * this.floor + 0.04 * Math.min(0.012, rms);
    this.near = speech
      ? Math.min(9, this.near + 1)
      : Math.max(0, this.near - 2);
    // Once the listener has taken the floor, keep new output queued through
    // clause pauses. Keep transmitting each input frame exactly once.
    // A prepared story is controlled by recognized commands. Keep echo
    // cancellation and mic transport active without cutting on room noise.
    const controlled =
      this.q[0]?.continuous || (this.continuous && this.gap > 0);
    if (controlled) this.floorFrames = 0;
    else if (this.floorFrames > 0)
      this.floorFrames = speech ? 40 : this.floorFrames - 1;
    else if ((!this.key || (!this.size && !this.gap)) && this.near >= 5)
      this.floorFrames = 40;
    if (
      !controlled &&
      !this.floorFrames &&
      this.key &&
      this.near >= 7 &&
      (this.size > 0 || this.gap > 0)
    ) {
      const gen = this.gen;
      this.report();
      // A second passage can already be queued when speech starts.
      this.rejected = Math.max(
        gen,
        this.q.at(-1)?.gen ?? gen,
        this.story?.q.at(-1)?.gen ?? gen,
      );
      this.floorFrames = 40;
      this.clear();
      this.port.postMessage({ cut: true, gen });
    }
    this.port.postMessage({ mic: this.input.buffer, level: quiet ? 0 : rms }, [
      this.input.buffer,
    ]);
    this.input = new Int16Array(320);
    this.i = 0;
  }
  report() {
    if (this.key)
      this.port.postMessage({
        played: this.played,
        gen: this.gen,
        base: this.base,
        job: this.job,
        section: this.section,
        time: currentTime,
        queued: this.size,
        levelOut: this.level || 0,
      });
  }
  process(inputs, outputs) {
    const input = inputs[0][0],
      out = outputs[0][0];
    // A suspended microphone route must not freeze queued output indefinitely.
    if (!input && this.floorFrames > 0)
      this.floorFrames = Math.max(
        0,
        this.floorFrames - out.length / (sampleRate * 0.02),
      );
    let peak = 0;
    for (let j = 0; j < out.length; j++) {
      let y = 0;
      if (this.gap > 0) this.gap--;
      if (this.wait > 0 || this.floorFrames > 0)
        this.wait = Math.max(0, this.wait - 1);
      else if (this.q.length) {
        const p = this.q[0],
          key = p.key;
        if (this.key !== key) {
          this.report();
          this.key = key;
          this.gen = p.gen;
          this.stream = p.stream;
          this.continuous = p.continuous;
          this.job = p.job;
          this.section = p.section;
          this.base = p.base || 0;
          this.played = this.base;
        }
        const i = Math.floor(this.pos),
          a = p.samples[i],
          b = p.samples[i + 1] ?? this.q[1]?.samples[0] ?? a;
        this.gain +=
          ((!this.continuous && this.near >= 2 ? 0.18 : 1) - this.gain) * 0.006;
        y = ((a + (b - a) * (this.pos - i)) / 32768) * this.gain;
        const step = 24000 / sampleRate;
        this.pos += step;
        this.played += step;
        this.size -= step;
        // Build a small lead for the next provider turn without changing pitch.
        // Extend only existing quiet pauses, never stretch voiced samples.
        if (p.liveStory && this.size < 45600) {
          this.quietFrames = Math.abs(y) < 0.007 ? this.quietFrames + 1 : 0;
          this.pauseBudget = Math.min(this.pauseBudget + 1, sampleRate);
          if (
            this.quietFrames >= sampleRate * 0.012 &&
            Math.abs(y) < 0.0015 &&
            this.pauseBudget >= sampleRate * 0.65
          ) {
            this.wait = Math.round(sampleRate * 0.045);
            this.pauseBudget = 0;
            this.quietFrames = 0;
          }
        }
        this.active = true;
        if (this.pos >= p.samples.length) {
          this.pos -= p.samples.length;
          this.q.shift();
          if (!this.q.length) {
            this.report();
            if (this.story) {
              if (!this.replyOpen) this.resumeStory();
            } else {
              this.port.postMessage({
                drained: true,
                seq: this.lastSeq,
                gen: this.gen,
                job: this.job,
                lastSample: Math.round(this.played),
              });
              this.size = 0;
              this.gap = this.stream ? Math.floor(sampleRate * 0.25) : 0;
            }
          }
        }
      }
      peak = Math.max(peak, Math.abs(y));
      out[j] = y;
      if (!this.muted && input) {
        let remaining = 16000;
        while (remaining > 0) {
          const w = Math.min(remaining, sampleRate - this.phase);
          this.sum += w * input[j];
          this.refsum += w * y;
          this.phase += w;
          remaining -= w;
          if (this.phase >= sampleRate) {
            const k = this.ri++ & 8191;
            this.ref[k] = this.refsum / sampleRate;
            this.low[k] =
              this.ref[k] +
              this.ref[(k - 1) & 8191] +
              this.ref[(k - 2) & 8191] +
              this.ref[(k - 3) & 8191];
            if (Math.abs(this.ref[k]) > 0.001) this.tail = 25;
            this.input[this.i++] = Math.max(
              -32768,
              Math.min(32767, Math.round((this.sum / sampleRate) * 32768)),
            );
            this.phase = this.sum = this.refsum = 0;
            if (this.i === 320) this.frame();
          }
        }
      }
    }
    this.level = peak;
    if (!this.wait && this.q.length && currentTime - (this.last || 0) > 0.08) {
      this.report();
      this.last = currentTime;
    }
    return true;
  }
}
registerProcessor("duplex", Duplex);
