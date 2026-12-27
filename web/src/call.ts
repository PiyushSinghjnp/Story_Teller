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
  generating = false;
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
  cursor?: { job: string; section: number; played: number; gen: number };
  constructor(
    public update: (data: Record<string, unknown>) => void,
    public resume = "",
    public test = false,
    public mark = false,
  ) {}
  send(data: unknown) {
    if (this.ws?.readyState === 1) this.ws.send(JSON.stringify(data));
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
          this.renderingStory = !!d.job;
          if (d.job) {
            if (prior && d.gen < prior.gen) return;
            this.cursor = {
              job: d.job,
              section: d.section,
              played,
              gen: d.gen,
            };
            if (!same || performance.now() - this.last > 250) {
              this.save();
              this.update({
                position:
                  (this.sectionStarts.get(d.job + "/" + d.section) ??
                    d.section * 60) +
                  played / 24000,
              });
            }
          }
        }
        if (d.drained) {
          clearTimeout(this.drainTimer);
          this.drainTimer = window.setTimeout(() => {
            if (this.ended) return;
            this.save();
            this.renderingStory = false;
            if (this.generating) this.send({ event: "underrun" });
            this.update({
              state: this.preparing
                ? "Preparing"
                : this.muted
                  ? "Muted"
                  : "Listening",
            });
            if (this.test && !this.generating) this.stop("Voice sample ended");
          }, 100);
        }
      };
      if (!this.test) await this.unmute();
      if (this.ended) return;
      this.ctx.onstatechange = () => {
        if (!this.ended && this.ctx.state !== "running") {
          this.mute();
          this.update({
            state: "Paused",
            notice: "Audio suspended. Tap unmute to recover.",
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
      state: this.ready ? "Listening" : "Connecting",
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
    this.update({ muted: true, state: "Muted" });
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
      if (d.error) {
        this.stop(d.error);
        return;
      }
      if (d.flush && d.gen !== undefined && d.gen < this.min) return;
      if (d.preparing !== undefined) {
        this.preparing = d.preparing;
        if (d.preparing && !this.renderingStory) d.state = "Preparing";
      }
      if (d.flush) {
        if (d.working === false && d.notice === undefined) d.notice = "";
        this.base = 0;
        this.flush();
        this.min = Math.max(this.min, d.gen ?? -1);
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
        if (this.resume) {
          this.send({ resume: this.resume, bookmark: this.mark });
          this.resume = "";
        }
      }
      if (d.startSeconds !== undefined && d.job)
        this.sectionStarts.set(d.job + "/" + d.startSection, d.startSeconds);
      if (d.base !== undefined) this.base = d.base;
      if (d.pcm) {
        if (d.gen < this.min || d.seq <= this.seq) return;
        clearTimeout(this.drainTimer);
        this.seq = d.seq;
        this.generating = true;
        if (d.job && this.preparing) {
          this.preparing = false;
          this.update({ notice: "" });
        }
        const samples = new Int16Array(
          Uint8Array.from(atob(d.pcm), (x) => x.charCodeAt(0)).buffer,
        );
        this.node?.port.postMessage(
          {
            samples,
            gen: d.gen,
            stream: true,
            liveStory: !!d.job && !d.cached,
            section: d.section,
            job: d.job,
            base: this.base,
          },
          [samples.buffer],
        );
        this.base = 0;
        this.update({ state: d.job ? "Narrating" : "Answering" });
        return;
      }
      if (d.turnEnd) this.generating = false;
      if (d.verified !== undefined)
        this.update({
          notice: d.verified
            ? "Transcript matched · approximate timing"
            : "Reading unverified · section recovery only",
        });
      this.update(d);
    };
    ws.onclose = () => {
      this.ready = false;
      if (this.renderingStory && this.cursor && !this.ended) {
        this.resume = this.cursor.job;
        this.mark = false;
      }
      this.flush();
      if (this.ended) return;
      if (this.tries++ < 3 && !this.test) {
        this.seq = 0;
        this.cursor = undefined;
        this.min = -1;
        this.node?.port.postMessage({ resetSequence: true });
        this.min = -1;
        this.update({
          state: "Reconnecting",
          notice: "Disconnected. Conversation context may be lost.",
        });
        setTimeout(
          () => this.connect(),
          600 * 2 ** this.tries + Math.random() * 300,
        );
      } else this.stop("Disconnected. Check pairing and network.");
    };
  }
  save() {
    this.last = performance.now();
    if (this.cursor) this.send(this.cursor);
  }
  flush() {
    clearTimeout(this.drainTimer);
    this.save();
    this.node?.port.postMessage({ flush: true });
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
