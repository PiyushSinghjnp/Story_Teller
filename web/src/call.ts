export async function api(op: string, id = "", value: unknown = "", code = "") {
  const r = await fetch("/api", {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Katha": "1" },
    body: JSON.stringify({ op, id, value, code }),
  });
  if (r.status === 401) throw Error("Pair this device");
  if (!r.ok)
    throw Error(
      (await r.json().catch(() => ({}))).error || "Connection refused",
    );
  return r.json();
}
export const signal = { level: 0 };
export class Call {
  ctx = new AudioContext({ latencyHint: "interactive" });
  stream?: MediaStream;
  node?: AudioWorkletNode;
  source?: MediaStreamAudioSourceNode;
  ws?: WebSocket;
  ended = false;
  muted = true;
  captureVersion = 0;
  ready = false;
  drainTimer = 0;
  endSeq?: number;
  drainedSeq?: number;
  continuous = false;
  pausing = false;
  private recording?: { job: string; voice: string; ratio: number };
  private buffered?: {
    section: number;
    offset: number;
    gen: number;
    seq: number;
  };
  private queued = 0;
  private rejoining = false;
  private preparingJob = "";
  private pausedStory = false;
  generating = false;
  private emptyReplyGeneration?: number;
  preparing = false;
  renderingStory = false;
  first = true;
  tries = 0;
  min = -1;
  last = 0;
  seq = 0;
  timer = 0;
  base = 0;
  sectionStarts = new Map<string, number>();
  ack = 0;
  cursor?: {
    job: string;
    section: number;
    played: number;
    gen: number;
    base: number;
    ack: number;
  };
  constructor(
    public update: (data: Record<string, unknown>) => void,
    public resume = "",
    public test = false,
    public startAt: "saved" | "bookmark" | "start" = "saved",
  ) {}
  send(data: unknown) {
    if (this.ws?.readyState === 1) this.ws.send(JSON.stringify(data));
  }
  pauseStory() {
    this.pausing = true;
    this.pausedStory = true;
    if (this.rejoining) {
      // Pause locally now and acknowledge it as soon as the socket is back.
      this.node?.port.postMessage({ flush: true });
      this.update({ state: "Paused", notice: "" });
      return;
    }
    this.send({ pause: true, cursor: this.cursor });
    this.flush();
    this.update({ state: "Paused", notice: "" });
  }
  async start() {
    try {
      await this.ctx.resume();
      await this.ctx.audioWorklet.addModule("/audio.js");
      if (this.ended) return;
      this.node = new AudioWorkletNode(this.ctx, "duplex", {
        outputChannelCount: [1],
      });
      this.node.connect(this.ctx.destination);
      this.node.port.onmessage = ({ data: d }) => {
        if (this.ended) return;
        if (d.mic) {
          if (
            this.ready &&
            !this.muted &&
            this.ws?.readyState === 1 &&
            this.ws.bufferedAmount < 16000
          )
            this.ws.send(d.mic);
          signal.level = Math.max(signal.level * 0.86, d.level * 4);
        }
        if (d.event) this.send(d);
        if (d.cut) {
          this.save();
          if (d.gen < this.min) return;
          this.min = d.gen + 1;
          this.renderingStory = false;
          clearTimeout(this.drainTimer);
          this.send({
            cut: true,
            gen: d.gen,
            generating: this.generating,
            cursor: this.cursor,
          });
          this.update({ state: "Interrupted" });
        }
        if (d.played !== undefined) {
          signal.level = d.levelOut;
          const latency =
            this.ctx.outputLatency || this.ctx.baseLatency || 0.06;
          const stamp = this.ctx.getOutputTimestamp?.().contextTime;
          const delayed =
            stamp && stamp > 0 ? Math.max(0, d.time - stamp) : latency;
          const prior = this.cursor;
          const same =
            prior &&
            prior.job === d.job &&
            prior.section === d.section &&
            prior.gen === d.gen;
          const played = Math.max(
            d.base ?? 0,
            same ? prior.played : 0,
            Math.floor(d.played - delayed * 24000),
          );
          if (this.first && played > 0) {
            this.first = false;
            this.send({ event: "first played" });
          }
          if (d.gen < this.min) return;
          this.renderingStory = !!d.job;
          if (d.job) {
            if (this.continuous)
              this.queued = Math.max(0, Math.floor(d.queued || 0));
            if (prior && d.gen < prior.gen) return;
            this.cursor = {
              job: d.job,
              section: d.section,
              played,
              gen: d.gen,
              base: d.base ?? 0,
              ack: ++this.ack,
            };
            if (!same || performance.now() - this.last > 250) {
              this.save();
              this.update({
                position:
                  (this.sectionStarts.get(d.job + "/" + d.section) ??
                    d.section * 60) +
                  played / 24000,
                ...(this.continuous
                  ? { title: "Section " + (d.section + 1) }
                  : {}),
              });
            }
          }
        }
        if (d.replyDrained) {
          this.renderingStory = true;
          this.update({ state: "Narrating" });
        }
        if (d.drained) {
          clearTimeout(this.drainTimer);
          this.drainTimer = window.setTimeout(
            () => {
              if (this.ended || d.seq !== this.seq || d.gen < this.min) return;
              if (
                d.job &&
                this.cursor &&
                this.cursor.job === d.job &&
                this.cursor.gen === d.gen
              ) {
                // The final sample has cleared the device buffer. Undo the
                // latency deduction on the last periodic cursor report.
                this.cursor.played = Math.max(this.cursor.played, d.lastSample);
                this.cursor.ack = ++this.ack;
                this.drainedSeq = d.seq;
                this.completePlayback();
              }
              this.save();
              this.renderingStory = false;
              // A spoken reply can finish before Gemini sends turnEnd.
              // Only more PCM from that same reply proves there was a gap.
              if (this.generating) {
                if (d.job) this.send({ event: "underrun" });
                else this.emptyReplyGeneration = d.gen;
              }
              this.update({
                state: this.pausedStory
                  ? "Paused"
                  : this.preparing
                    ? "Preparing"
                    : this.muted
                      ? "Muted"
                      : "Listening",
              });
              if (this.test && !this.generating)
                this.stop("Voice sample ended");
            },
            Math.max(
              100,
              1000 * (this.ctx.outputLatency || this.ctx.baseLatency || 0),
            ),
          );
        }
      };
      if (!this.test) await this.unmute();
      if (this.ended) return;
      this.ctx.onstatechange = () => {
        if (!this.ended && this.ctx.state !== "running") {
          this.send({
            cut: true,
            suspended: true,
            cursor: this.cursor,
            generating: this.generating,
          });
          this.flush();
          this.mute();
          this.update({
            state: "Paused",
            notice: "Audio suspended. Tap unmute, then ask to resume.",
          });
          void api("audio", "", "suspended").catch(() => {});
        }
      };
      navigator.mediaDevices?.addEventListener("devicechange", this.changed);
      this.connect();
    } catch (e) {
      const denied = e instanceof DOMException && e.name === "NotAllowedError";
      this.stop(
        denied
          ? "Microphone permission denied. Allow access in browser settings."
          : "Audio unavailable. Check your microphone and HTTPS.",
      );
      void api("audio", "", denied ? "permission denied" : "audio error").catch(
        () => {},
      );
    }
  }
  changed = () => {
    this.node?.port.postMessage({ route: true });
    this.update({ notice: "Audio route changed. Check input and volume." });
    void api("audio", "", "device changed").catch(() => {});
  };
  async unmute() {
    if (this.ended || !this.muted) return;
    const version = ++this.captureVersion;
    await this.ctx.resume();
    if (this.ended || version !== this.captureVersion) return;
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: {
        echoCancellation: true,
        noiseSuppression: true,
        autoGainControl: false,
        channelCount: 1,
      },
    });
    if (this.ended || version !== this.captureVersion) {
      stream.getTracks().forEach((t) => t.stop());
      return;
    }
    this.stream = stream;
    if (stream.getAudioTracks()[0].getSettings().echoCancellation === false)
      this.update({
        notice: "Browser echo cancellation is off. Headphones can help.",
      });
    this.source = this.ctx.createMediaStreamSource(stream);
    this.source.connect(this.node!);
    stream.getAudioTracks()[0].onended = () => {
      if (this.stream === stream) this.mute();
    };
    this.muted = false;
    this.node?.port.postMessage({ mute: false });
    this.send({ mute: false });
    this.update({
      muted: false,
      state: this.renderingStory
        ? "Narrating"
        : this.pausedStory
          ? "Paused"
          : this.preparing
            ? "Preparing"
            : this.ready
              ? "Listening"
              : "Connecting",
    });
  }
  mute() {
    this.captureVersion++;
    this.muted = true;
    this.stream?.getTracks().forEach((t) => t.stop());
    this.stream = undefined;
    this.source?.disconnect();
    this.source = undefined;
    this.node?.port.postMessage({ mute: true });
    this.send({ mute: true });
    this.update({
      muted: true,
      state: this.renderingStory
        ? "Narrating"
        : this.pausedStory
          ? "Paused"
          : this.preparing
            ? "Preparing"
            : "Muted",
    });
  }
  connect() {
    if (this.ended) return;
    const ws = (this.ws = new WebSocket(
      location.origin.replace(/^http/, "ws") + "/live",
      "katha-v1",
    ));
    ws.onmessage = (e) => {
      if (this.ended || this.ws !== ws) return;
      const d = JSON.parse(e.data);
      if (d.detached) {
        this.min = -1;
        this.seq = 0;
        this.flush();
        this.node?.port.postMessage({ resetSequence: true });
        this.cursor = undefined;
        this.pausing = false;
      }
      if (d.attached) {
        this.rejoining = false;
        this.tries = 0;
        if (this.pausing) {
          this.pauseStory();
          return;
        }
      }
      if (d.error || d.callEnded) {
        this.stop(d.error || d.notice);
        return;
      }
      if (d.flush && d.gen !== undefined && d.gen < this.min) return;
      if (d.voiceOffline) this.ready = false;
      if (d.state === "Paused") this.pausedStory = true;
      if (d.state === "Preparing" || d.storyEnded || (d.pcm && d.job))
        this.pausedStory = false;
      if (d.flush) {
        this.pausing = false;
        if (d.working === false && d.notice === undefined) d.notice = "";
        this.base = 0;
        this.min = Math.max(this.min, d.gen ?? -1);
        this.flush();
      }
      if (d.preparing !== undefined) {
        this.preparing = d.preparing;
        if (d.preparing && !this.renderingStory) d.state = "Preparing";
      }
      if (d.continuous && d.job && d.state === "Preparing") {
        this.preparingJob = d.job;
        d.storyEnded = false;
      }
      if (
        d.state === "Paused" ||
        (d.preparing === false && d.state === "Listening")
      )
        this.preparingJob = "";
      if (d.starts?.length && d.job) {
        this.recording = { job: d.job, voice: d.voice, ratio: d.ratio };
        this.preparingJob = "";
        this.continuous = true;
        d.storyEnded = false;
        d.minutes = d.starts.length;
        d.wpm = null;
        d.recordingSection = null;
        d.starts.forEach((pos: number, n: number) =>
          this.sectionStarts.set(d.job + "/" + n, pos),
        );
      }
      if (d.endOfStory !== undefined) {
        this.generating = false;
        this.endSeq = d.endOfStory;
        this.completePlayback();
      }
      if (d.state === "Reconnecting") {
        this.seq = 0;
        this.node?.port.postMessage({ resetSequence: true });
        this.ready = false;
        this.min = -1;
      }
      if (d.ready) {
        this.min = -1;
        this.ready = true;
        this.send({ mute: this.muted });
        if (!this.muted) this.send({ event: "capture" });
        if (this.test) {
          this.send({ text: "Say only नमस्ते, this is Katha." });
          this.timer = window.setTimeout(
            () => this.stop("Voice test finished"),
            12000,
          );
        }
        if (
          this.rejoining &&
          this.buffered &&
          this.recording &&
          this.ctx.state === "running"
        ) {
          this.send({
            continueCache: {
              ...this.recording,
              ...this.buffered,
              queued: this.queued,
            },
            cursor: this.cursor,
          });
          return;
        }
        if (this.resume && this.ctx.state === "running") {
          this.send({
            resume: this.resume,
            bookmark: this.startAt === "bookmark",
            restart: this.startAt === "start",
          });
          this.startAt = "saved";
          this.resume = "";
        }
      }
      if (this.ctx.state !== "running") return;
      if (d.startSeconds !== undefined && d.job)
        this.sectionStarts.set(d.job + "/" + d.startSection, d.startSeconds);
      if (
        d.pcm !== undefined &&
        (this.pausing || d.gen < this.min || d.seq <= this.seq)
      )
        return;
      if (d.base !== undefined && d.pcm === undefined) this.base = d.base;
      if (d.pcm !== undefined) {
        if (typeof d.pcm !== "string" || !d.pcm) return;
        let raw: string;
        try {
          raw = atob(d.pcm);
        } catch {
          return;
        }
        if (!raw.length || raw.length % 2) return;
        clearTimeout(this.drainTimer);
        if (
          !d.job &&
          this.emptyReplyGeneration !== undefined &&
          this.emptyReplyGeneration === d.gen
        )
          this.send({ event: "underrun" });
        this.emptyReplyGeneration = undefined;
        this.seq = d.seq;
        this.generating = true;
        if (d.job && this.preparing) {
          this.preparing = false;
          this.update({ notice: "" });
        }
        const samples = new Int16Array(
          Uint8Array.from(raw, (x) => x.charCodeAt(0)).buffer,
        );
        if (d.continuous && this.recording?.job === d.job) {
          this.buffered = {
            section: d.section,
            offset: (d.base ?? this.base) + samples.length,
            gen: d.gen,
            seq: d.seq,
          };
        }
        this.node?.port.postMessage(
          {
            samples,
            seq: d.seq,
            gen: d.gen,
            stream: true,
            liveStory: !!d.job && !d.cached,
            continuous: !!d.continuous,
            liveReply: !d.job,
            section: d.section,
            job: d.job,
            base: d.base ?? this.base,
          },
          [samples.buffer],
        );
        if (d.job) this.base = 0;
        this.update({ state: d.job ? "Narrating" : "Answering" });
        return;
      }
      if (d.turnEnd) {
        this.emptyReplyGeneration = undefined;
        this.generating = false;
        this.node?.port.postMessage({ turnEnd: true, seq: this.seq });
      }
      if (d.verified !== undefined && !d.continuous)
        this.update({
          notice: d.verified
            ? "Transcript matched · approximate timing"
            : "Reading unverified · section recovery only",
        });
      if (!this.rejoining || !d.state) this.update(d);
    };
    ws.onclose = () => {
      if (this.ws !== ws || this.ended) return;
      this.ready = false;
      this.rejoining = !!(
        this.continuous &&
        this.recording &&
        this.buffered &&
        this.ctx.state === "running"
      );
      if (this.tries++ < 3 && !this.test) {
        if (this.rejoining) {
          // Retain the exact worklet position and all accepted packets.
          this.endSeq = undefined;
          this.update({
            voiceOffline: true,
            notice: "Reconnecting. Playing buffered audio.",
          });
        } else {
          if ((this.renderingStory && this.cursor) || this.preparingJob) {
            this.resume = this.preparingJob || this.cursor!.job;
            this.startAt = "saved";
          }
          this.flush();
          this.seq = 0;
          this.cursor = undefined;
          this.node?.port.postMessage({ resetSequence: true });
          this.min = -1;
          this.update({
            state: "Reconnecting",
            notice: "Disconnected. Conversation context may be lost.",
          });
        }
        setTimeout(
          () => this.connect(),
          600 * 2 ** this.tries + Math.random() * 300,
        );
      } else this.stop("Disconnected. Check pairing and network.");
    };
  }
  completePlayback() {
    if (
      this.endSeq === undefined ||
      this.endSeq !== this.drainedSeq ||
      !this.cursor
    )
      return;
    this.send({ ...this.cursor, drained: this.endSeq });
    this.endSeq = undefined;
    this.continuous = false;
    this.update({
      position:
        (this.sectionStarts.get(this.cursor.job + "/" + this.cursor.section) ??
          this.cursor.section * 60) +
        this.cursor.played / 24000,
    });
  }
  save() {
    this.last = performance.now();
    if (this.cursor) this.send(this.cursor);
  }
  flush() {
    clearTimeout(this.drainTimer);
    this.save();
    this.node?.port.postMessage({ flush: true, minGen: this.min });
    this.continuous = this.rejoining = false;
    this.recording = this.buffered = undefined;
    this.queued = 0;
    this.preparingJob = "";
    this.emptyReplyGeneration = undefined;
    this.endSeq = this.drainedSeq = undefined;
    this.generating = false;
    this.preparing = false;
    this.renderingStory = false;
    signal.level = 0;
  }
  stop(notice = "") {
    if (this.ended) return;
    this.ended = true;
    this.flush();
    this.mute();
    this.ws?.close();
    this.node?.disconnect();
    void this.ctx.close();
    clearTimeout(this.timer);
    navigator.mediaDevices?.removeEventListener("devicechange", this.changed);
    this.update({ state: "Idle", notice, ended: true });
  }
}
