import { useState, useRef, useEffect } from "react";
import { createRoot } from "react-dom/client";
import {
  Settings,
  Check,
  ShieldCheck,
  History,
  Mic,
  MicOff,
  PhoneOff,
  Pause,
  Play,
  Keyboard,
  X,
  AudioLines,
  BookOpen,
  Bookmark,
  Timer,
  Activity,
  ChevronRight,
  Trash2,
} from "lucide-react";
import "@fontsource/cormorant-garamond/latin-500.css";
import "@fontsource/noto-sans-devanagari/devanagari-400.css";
import "./style.css";
import { api, Call } from "./call";
import { ProviderCard } from "./ProviderCard";
import { Orb } from "./orb";
const voices = ["gemini-live-1", "gemini-4-live"];
const names = ["Gemini Live 1", "Gemini 4 Live"];
const clock = (s: number) =>
  Math.floor(s / 60) + ":" + String(Math.floor(s % 60)).padStart(2, "0");
function playbackAction(row: any[]) {
  const [, , status, n, pos, minutes, , , count, , , progress] = row;
  if (status === "cancelled") return "";
  if (progress?.continuous) {
    if (["writing", "queued"].includes(status)) return "Resume preparation";
    if (status === "failed") return "";
    if (progress.ended) return "Play again";
    if (!n && !pos && count) {
      if (progress.recorded === minutes) return "Play";
      return progress.recorded ? "Resume recording" : "Prepare audio";
    }
  }
  return count ? "Resume" : "";
}
function ResearchSources({
  data,
}: {
  data: {
    source: string;
    entries: {
      title: string;
      url: string;
      episodes?: string[];
      engine?: string;
      edition?: string;
    }[];
  };
}) {
  const [term, setTerm] = useState("");
  const rows = data.entries.filter((x) =>
    x.title.toLowerCase().includes(term.trim().toLowerCase()),
  );
  return (
    <>
      <p>
        {data.source} · {data.entries.length} links
      </p>
      <p>
        Source order may differ from the spoken answer. Titles can contain
        spoilers.
      </p>
      <input
        type="search"
        aria-label="Search scripture sources"
        placeholder="Search titles"
        value={term}
        onChange={(e) => setTerm(e.target.value)}
      />
      {!rows.length && <p>No matching titles.</p>}
      {rows.map((x) => (
        <article key={x.url}>
          <a href={x.url} target="_blank" rel="noreferrer">
            {x.title}
          </a>
          {x.episodes?.map((name) => (
            <p key={name}>{name}</p>
          ))}
          {x.edition && (
            <p>{[x.engine, x.edition].filter(Boolean).join(" · ")}</p>
          )}
        </article>
      ))}
    </>
  );
}
function App() {
  const [prefs, P] = useState<any>({ voice: voices[0] }),
    [data, D] = useState<any>({ state: "Idle" }),
    [sheet, S] = useState(""),
    [feedback, F] = useState(""),
    [history, H] = useState<any[]>([]),
    [limit, setLimit] = useState<string | null>(null),
    [list, L] = useState<any[]>([]),
    [loading, setLoading] = useState(true),
    [savingVoice, setSavingVoice] = useState(false),
    [online, O] = useState(navigator.onLine);
  const dialog = useRef<HTMLDialogElement>(null),
    call = useRef<Call | null>(null),
    timer = useRef(0);
  const update = (patch: Record<string, unknown>) => {
    if (patch.ended) {
      call.current = null;
      clearTimeout(timer.current);
      D({ state: "Idle", notice: patch.notice });
      void refresh();
      return;
    }
    D((x: any) => ({
      ...x,
      ...(patch.job && patch.job !== x.job
        ? {
            position: 0,
            title: "",
            minutes: 0,
            wpm: null,
            recordingSection: null,
            durationSeconds: 0,
            continuous: false,
            storyEnded: false,
          }
        : {}),
      ...patch,
    }));
  };
  const fail = (e: Error) => {
    F(e.message);
    if (e.message === "Pair this device") {
      P({ voice: voices[0] });
      S("Pair device");
    }
  };
  async function refresh() {
    try {
      const state = await api("state");
      const history = await api("history");
      P(state);
      H(history);
    } catch (e) {
      if ((e as Error).message !== "Pair this device") fail(e as Error);
      else P({ voice: voices[0] });
    } finally {
      setLoading(false);
    }
  }
  const sheetRequest = useRef(0);
  const pendingLimit = useRef(Promise.resolve());
  const limitRevision = useRef(0);
  function changeLimit(value: string | null) {
    setLimit(value);
    const revision = ++limitRevision.current;
    if (
      value !== null &&
      (!Number.isInteger(+value) || +value < 1 || +value > 120)
    )
      return;
    pendingLimit.current = pendingLimit.current.then(async () => {
      if (revision !== limitRevision.current) return;
      await action(value === null ? "reset" : "limit", "", Number(value));
      if (revision === limitRevision.current) setLimit(null);
    });
  }
  function open(title: string, op = "", id = "") {
    const request = ++sheetRequest.current;
    L([]);
    F("");
    S(title);
    if (op)
      void api(op, id)
        .then((rows) => {
          if (request === sheetRequest.current) L(rows);
        })
        .catch((e) => {
          if (request === sheetRequest.current) fail(e);
        });
  }
  useEffect(() => {
    void refresh();
    const on = () => {
      O(navigator.onLine);
      if (navigator.onLine) void refresh();
    };
    const close = () => call.current?.stop();
    window.addEventListener("online", on);
    window.addEventListener("offline", on);
    window.addEventListener("pagehide", close);
    return () => {
      window.removeEventListener("online", on);
      window.removeEventListener("offline", on);
      window.removeEventListener("pagehide", close);
    };
  }, []);
  useEffect(() => {
    if (sheet && !dialog.current?.open) dialog.current?.showModal();
    else if (!sheet) dialog.current?.close();
  }, [sheet]);
  const pollHistory =
    sheet === "History" ||
    history.some((x) => ["writing", "queued"].includes(x[2]));
  useEffect(() => {
    if (pollHistory) {
      const i = setInterval(refresh, 4000);
      return () => clearInterval(i);
    }
  }, [pollHistory]);
  const paired = !!prefs.device;
  function settings() {
    open(paired ? "Settings" : "Pair device");
  }
  async function action(
    op: string,
    id = "",
    value: unknown = "",
    msg = "Saved",
  ) {
    F("Checking…");
    try {
      await api(op, id, value);
      await refresh();
      F(msg);
      return true;
    } catch (e) {
      fail(e as Error);
      return false;
    }
  }
  function start(
    id = "",
    test = false,
    startAt: "saved" | "bookmark" | "start" = "saved",
  ) {
    if (!paired || !prefs.google || !voices.includes(prefs.voice)) {
      settings();
      return;
    }
    if (call.current || !online || loading || savingVoice) return;
    S("");
    D({ state: "Connecting", muted: test, job: id });
    try {
      call.current = new Call(update, id, test, startAt);
      void call.current.start();
    } catch {
      update({ ended: true, notice: "Web Audio unavailable" });
    }
  }
  const live = data.state !== "Idle";
  const selector = (
    <div className="voices" role="group" aria-label="Voice model">
      {names.map((name, i) => (
        <button
          disabled={live || loading || savingVoice}
          aria-pressed={prefs.voice === voices[i]}
          key={name}
          onClick={async () => {
            if (!paired) return settings();
            if (prefs.voice === voices[i]) return;
            setSavingVoice(true);
            try {
              await api("voice", "", voices[i]);
              P((old: any) => ({ ...old, voice: voices[i] }));
              F("");
            } catch (e) {
              fail(e as Error);
              update({ notice: (e as Error).message });
            } finally {
              setSavingVoice(false);
            }
          }}
        >
          {prefs.voice === voices[i] && <Check size={16} />}
          {name}
        </button>
      ))}
    </div>
  );
  const recent = history.find(playbackAction);
  const openStory = (row: any[]) =>
    start(row[0], false, row[11]?.ended ? "start" : "saved");
  return (
    <main>
      <header>
        <button
          aria-label="History"
          disabled={loading}
          onClick={() => (paired ? open("History") : settings())}
        >
          <History />
        </button>
        <h1>Katha</h1>
        <button aria-label="Settings" disabled={loading} onClick={settings}>
          <Settings />
        </button>
      </header>
      <div className="scene">
        <Orb state={data.state} />
      </div>
      <div className="bottom">
        <div role="status">
          {!online ? (
            <b>Disconnected · waiting for network</b>
          ) : live ? (
            <>
              <h2>{data.state}</h2>
              {data.state === "Preparing" && data.recordingSection ? (
                <>
                  <small>
                    Recording section {data.recordingSection} of {data.minutes}
                  </small>
                  <progress
                    aria-label="Recording progress"
                    value={data.recordingSection - 1}
                    max={data.minutes}
                  />
                </>
              ) : data.state === "Preparing" &&
                data.job &&
                !data.durationSeconds ? (
                <progress aria-label="Preparing story" />
              ) : (
                data.job && (
                  <>
                    <small>
                      {data.title || "Your story"} · {clock(data.position || 0)}
                      {data.durationSeconds
                        ? " / " + clock(data.durationSeconds)
                        : ""}
                      {data.wpm ? " · " + data.wpm + " WPM target" : ""}
                    </small>
                    <progress
                      value={data.position || 0}
                      aria-label="Playback progress"
                      max={data.durationSeconds || (data.minutes || 120) * 60}
                    />
                  </>
                )
              )}
            </>
          ) : (
            <>
              <h2>What shall I tell you?</h2>
              <p>Hindi, English or Hinglish</p>
            </>
          )}
        </div>
        {data.notice && <small>{data.notice}</small>}
        {live && data.working && (
          <button
            className="link"
            onClick={() => call.current?.send({ stopTask: true })}
          >
            Stop task
          </button>
        )}
        {live && data.discovery && (
          <button className="link" onClick={() => open("Research sources")}>
            <BookOpen size={17} /> {data.discovery.source}{" "}
            <ChevronRight size={15} />
          </button>
        )}
        {live && data.accept && (
          <button
            className="gold"
            onClick={() =>
              call.current?.send({ resume: data.accept, accepted: true })
            }
          >
            Accept best-effort replay
          </button>
        )}
        {!live ? (
          <>
            {!voices.includes(prefs.voice) && (
              <b>Choose a voice before connecting</b>
            )}
            {selector}
            <button
              disabled={!online || loading || savingVoice}
              className="gold"
              onClick={() => start()}
            >
              <AudioLines /> Start Live Voice Call
            </button>
            {recent ? (
              <button className="link" onClick={() => openStory(recent)}>
                {playbackAction(recent)} · {String(recent[1]).slice(0, 29)}{" "}
                <ChevronRight size={16} />
              </button>
            ) : (
              <button className="link" disabled={loading} onClick={settings}>
                {loading
                  ? "Connecting…"
                  : paired
                    ? "Voice & privacy"
                    : "Pair this device"}{" "}
                <ChevronRight size={16} />
              </button>
            )}
          </>
        ) : (
          <>
            <div className="controls">
              <button
                aria-label={data.muted ? "Unmute" : "Mute"}
                onClick={() =>
                  data.muted
                    ? call.current
                        ?.unmute()
                        .catch(() =>
                          update({ notice: "Microphone unavailable" }),
                        )
                    : call.current?.mute()
                }
              >
                {data.muted ? <MicOff /> : <Mic />}
              </button>
              <button
                aria-label="End call"
                className="red"
                onClick={() => call.current?.stop()}
              >
                <PhoneOff />
              </button>
              <button aria-label="Keyboard" onClick={() => open("Keyboard")}>
                <Keyboard />
              </button>
            </div>
            <div className="tools">
              {data.job && (
                <>
                  {data.continuous &&
                    !data.storyEnded &&
                    (data.state === "Paused" ||
                      data.state === "Narrating" ||
                      (data.state === "Preparing" &&
                        data.recordingSection)) && (
                      <button
                        aria-label={
                          data.state === "Paused"
                            ? "Resume story"
                            : "Pause story"
                        }
                        onClick={() =>
                          data.state === "Paused"
                            ? call.current?.send({ resume: data.job })
                            : call.current?.pauseStory()
                        }
                      >
                        {data.state === "Paused" ? <Play /> : <Pause />}
                      </button>
                    )}
                  <button
                    aria-label="Sources"
                    onClick={() => open("Sources", "sources", data.job)}
                  >
                    <BookOpen />
                  </button>
                  <button
                    aria-label="Bookmark"
                    onClick={() =>
                      void action("bookmark", data.job).then((saved) =>
                        update({
                          notice: saved
                            ? "Check History for bookmark"
                            : "Could not save bookmark",
                        }),
                      )
                    }
                  >
                    <Bookmark />
                  </button>
                </>
              )}
              <button
                aria-label="Sleep timer"
                onClick={() => open("Sleep timer")}
              >
                <Timer />
              </button>
              {data.job && (
                <button
                  onClick={() => {
                    call.current?.flush();
                    call.current?.send({ cut: true, generating: true });
                    void action("cancel", data.job).then((ok) =>
                      update(
                        ok
                          ? { job: "", notice: "Story cancelled" }
                          : {
                              notice:
                                "Could not cancel the story. Retry from History.",
                            },
                      ),
                    );
                  }}
                >
                  Cancel story
                </button>
              )}
            </div>
          </>
        )}
      </div>
      <dialog ref={dialog} aria-label={sheet} onCancel={() => S("")}>
        <div className="bar">
          <h2>{sheet}</h2>
          <button aria-label="Close" onClick={() => S("")}>
            <X />
          </button>
        </div>
        {feedback && <p role="status">{feedback}</p>}
        {sheet === "Pair device" && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              const code = String(
                new FormData(e.currentTarget).get("code"),
              ).trim();
              void api("pair", "", "", code)
                .then(refresh)
                .then(() => open("Settings"))
                .catch(() => F("Invalid or used code"));
            }}
          >
            <p>
              Enter the one-time code from the Katha terminal or another paired
              device.
            </p>
            <input
              name="code"
              required
              aria-label="Pairing code"
              autoComplete="off"
              placeholder="Pairing code"
            />
            <button className="gold">Pair device</button>
          </form>
        )}
        {sheet === "Settings" && (
          <>
            <div className="safety">
              <ShieldCheck size={18} /> Gemini handles voice. Your selected
              NVIDIA model processes questions, research and writing. Public
              search terms go to online sources.
            </div>
            <ProviderCard
              provider="google"
              saved={prefs.google}
              writer={prefs.writer}
              live={live || savingVoice}
              refresh={refresh}
              testVoice={() => start("", true)}
            >
              {selector}
            </ProviderCard>
            <ProviderCard
              provider="nvidia"
              saved={prefs.nvidia}
              writer={prefs.writer}
              live={live}
              refresh={refresh}
              testVoice={() => {}}
            />
            <details className="storyOptions">
              <summary>Story preferences</summary>
              <label>
                Playback
                <select
                  disabled={live}
                  value={
                    prefs.precise
                      ? "precise"
                      : prefs.continuous
                        ? "continuous"
                        : "quick"
                  }
                  onChange={(e) => action("playback", "", e.target.value)}
                >
                  <option value="continuous">
                    Continuous · prepare all audio first
                  </option>
                  <option value="quick">Quick Start</option>
                  <option value="precise">
                    Precise Duration · render before listening
                  </option>
                </select>
              </label>
              {prefs.continuous && (
                <small>
                  Allow extra time before the story begins. Say “pause” or “रुको”
                  to stop, then “continue” or “आगे सुनाओ” to resume.
                </small>
              )}
              <label>
                Default style
                <select
                  value={prefs.style}
                  onChange={(e) => action("style", "", e.target.value)}
                >
                  {[
                    "Kathavachak",
                    "Cinematic",
                    "Documentary",
                    "Bedtime",
                    "Suspense",
                    "Friendly",
                    "Audiobook",
                  ].map((x) => (
                    <option key={x}>{x}</option>
                  ))}
                </select>
              </label>
              <label>
                Maximum minutes per story
                <input
                  type="number"
                  min="1"
                  max="120"
                  value={limit ?? prefs.limit ?? 120}
                  onChange={(e) => changeLimit(e.target.value)}
                  onBlur={(e) => {
                    if (!e.target.validity.valid || !e.target.value)
                      setLimit(null);
                  }}
                />
              </label>
              <p>
                Continuous and Precise Duration prepare the full recording and
                may use extra quota. Quick Start streams as the voice reads.
                Writing continues after hang-up.
              </p>
            </details>
            <details>
              <summary>Voice & privacy</summary>
              <p>
                Microphone and playback run together. In Continuous mode, ask to
                pause or use the pause button. Anyone using this laptop can open
                local Katha unless local pairing is enabled.
              </p>
            </details>
            <button onClick={() => open("Devices", "devices")}>
              Paired devices
            </button>
            <button onClick={() => open("Diagnostics", "events")}>
              <Activity /> Diagnostics
            </button>
            <button disabled={live} onClick={() => changeLimit(null)}>
              Reset preferences
            </button>
          </>
        )}
        {sheet === "Devices" && (
          <>
            <button
              onClick={() =>
                api("invite")
                  .then((x) => F("One-time code · " + x))
                  .catch(fail)
              }
            >
              Pair another device
            </button>
            {list.map(([id, t]) => (
              <article key={id}>
                {id === prefs.device ? "This device" : id.slice(0, 7)} ·{" "}
                {new Date(t * 1000).toLocaleString()}
                <button
                  onClick={() =>
                    api("revoke", id)
                      .then(() =>
                        id === prefs.device
                          ? location.reload()
                          : open("Devices", "devices"),
                      )
                      .catch(fail)
                  }
                >
                  Revoke
                </button>
              </article>
            ))}
          </>
        )}
        {sheet === "History" &&
          (history.length ? (
            history.map((row) => {
              const [
                id,
                title,
                status,
                n,
                pos,
                min,
                error,
                mark,
                count,
                before,
                bookmarkBefore,
                progress,
              ] = row;
              const control = playbackAction(row);
              const writing =
                progress?.continuous && ["queued", "writing"].includes(status);
              return (
                <article key={id}>
                  <h3>{title}</h3>
                  <small>
                    {writing ? (
                      <>
                        {status === "queued" ? "Queued" : "Writing"}
                        {progress.scenes
                          ? " · " +
                            progress.drafted +
                            "/" +
                            progress.scenes +
                            " scenes drafted"
                          : ""}
                      </>
                    ) : progress?.continuous && status === "ready" ? (
                      <>
                        {progress.ended
                          ? "Finished"
                          : progress.recorded === min
                            ? "Ready to play"
                            : "Story written"}{" "}
                        · {progress.recorded}/{min} sections recorded
                      </>
                    ) : (
                      <>
                        {status} · {count}/{min} sections
                      </>
                    )}
                    {!writing && (n || pos || !progress?.continuous)
                      ? " · " +
                        clock((before ?? n * 60) + pos / 24000) +
                        " played"
                      : ""}{" "}
                    {error}{" "}
                    {mark &&
                      " · Bookmark " +
                        clock(
                          (bookmarkBefore ?? +mark.split(":")[0] * 60) +
                            mark.split(":")[1] / 24000,
                        )}
                  </small>
                  <div>
                    {control && (
                      <button disabled={live} onClick={() => openStory(row)}>
                        {control}
                      </button>
                    )}
                    {mark && (
                      <button
                        disabled={live || status === "cancelled"}
                        onClick={() => start(id, false, "bookmark")}
                      >
                        From bookmark
                      </button>
                    )}
                    <button onClick={() => open("Sources", "sources", id)}>
                      Sources
                    </button>
                    {status === "failed" && (
                      <button onClick={() => action("retry", id)}>
                        Retry writing
                      </button>
                    )}
                    {status !== "cancelled" && (
                      <button onClick={() => action("cancel", id)}>
                        Cancel
                      </button>
                    )}
                    <button
                      aria-label="Delete"
                      onClick={() => action("delete", id)}
                    >
                      <Trash2 />
                    </button>
                  </div>
                </article>
              );
            })
          ) : (
            <p>Your stories will appear here.</p>
          ))}
        {sheet === "Research sources" && data.discovery && (
          <ResearchSources data={data.discovery} />
        )}
        {sheet === "Sources" && (
          <>
            <p>Full story notes may contain spoilers.</p>
            {list.map(([n, x]) => {
              let notes;
              try {
                notes = JSON.parse(x);
              } catch {
                return <p key={n}>Source notes unavailable</p>;
              }
              const sources = Array.isArray(notes?.sources)
                ? notes.sources
                : [];
              const claims = notes?.claims;
              return (
                <details key={n}>
                  <summary>Section {n + 1}</summary>
                  {sources.map((s: any) => (
                    <article key={s.sourceId ?? s.url ?? s.title}>
                      {s.url ? (
                        <a href={s.url} target="_blank" rel="noreferrer">
                          {s.title}
                        </a>
                      ) : (
                        <strong>{s.title}</strong>
                      )}
                      <p>{[s.engine, s.edition].filter(Boolean).join(" · ")}</p>
                      {s.evidence}
                    </article>
                  ))}
                  {Array.isArray(claims) &&
                    claims.map((c: any, i: number) => (
                      <p key={i}>
                        {String(c?.kind)} · {String(c?.claim)} ·{" "}
                        {sources[c?.sourceIndex]?.title || "No linked source"}{" "}
                        {String(c?.locator || "")}
                        {typeof c?.passage === "string" && (
                          <small>
                            {" · "}
                            {c.passage}
                          </small>
                        )}
                      </p>
                    ))}
                </details>
              );
            })}
          </>
        )}
        {sheet === "Diagnostics" && (
          <>
            <p>Usage and cost unknown. Times are local.</p>
            <button
              onClick={() =>
                api("clear")
                  .then(() => L([]))
                  .catch(fail)
              }
            >
              Clear events
            </button>
            {list.map(([t, c, e, m, id], i) => (
              <article key={i}>
                {new Date(t * 1000).toLocaleString()} · {c} · {e} · {m}{" "}
                {id.slice(0, 6)}
              </article>
            ))}
          </>
        )}
        {sheet === "Keyboard" && (
          <form
            onSubmit={(e) => {
              e.preventDefault();
              const form = new FormData(e.currentTarget);
              const document = String(form.get("document") || "").trim();
              const verbatim = form.has("reading");
              const consent = form.has("consent");
              if (verbatim && (!document || !consent)) {
                F("Attach your text and confirm best-effort reading first.");
                return;
              }
              const message = {
                text:
                  String(form.get("text") || "") +
                  (document
                    ? verbatim
                      ? " [Read my attached document verbatim. I accept a best-effort reading.]"
                      : " [Retell my attached document using only its text.]"
                    : ""),
                ...(document ? { document, verbatim, consent } : {}),
              };
              if (
                new TextEncoder().encode(document).length > 48000 ||
                new TextEncoder().encode(JSON.stringify(message)).length > 65000
              ) {
                F("Please shorten this attachment to fit the call.");
                return;
              }
              if (!call.current?.ready) {
                F("Wait for the call to connect.");
                return;
              }
              if (call.current.continuous) call.current.save();
              else call.current.flush();
              call.current.send(message);
              S("");
            }}
          >
            <input
              aria-label="Message"
              name="text"
              required
              autoFocus
              placeholder="Type to Katha"
            />
            <details className="attachment">
              <summary>Use my own text</summary>
              <p>
                Paste or open a text file for your next story. Up to 48 KB. This
                stays in private story history and uses the selected AI
                providers. No web search.
              </p>
              <input
                type="file"
                aria-label="Open text file"
                accept=".txt,.md,text/plain,text/markdown"
                onChange={async (e) => {
                  const file = e.currentTarget.files?.[0],
                    box = e.currentTarget.form?.elements.namedItem("document");
                  if (!file || !(box instanceof HTMLTextAreaElement)) return;
                  box.value = "";
                  if (file.size > 48000) {
                    F("Choose a file under 48 KB.");
                    return;
                  }
                  try {
                    box.value = await file.text();
                    F("");
                  } catch {
                    F("Could not read the file.");
                  }
                }}
              />
              <textarea
                rows={5}
                name="document"
                aria-label="Story text"
                placeholder="Paste your story here"
              />
              <label>
                <input type="checkbox" name="reading" /> Read my text word for
                word
              </label>
              <label>
                <input type="checkbox" name="consent" /> I accept a best-effort
                reading. Words and timing may differ.
              </label>
            </details>
            <button>Send</button>
          </form>
        )}
        {sheet === "Sleep timer" &&
          [10, 20, 30, 60, 0].map((n) => (
            <button
              key={n}
              onClick={() => {
                clearTimeout(timer.current);
                if (n)
                  timer.current = window.setTimeout(
                    () => call.current?.stop(),
                    60000 * n,
                  );
                S("");
                update({
                  notice: n ? "Sleep timer · " + n + " min" : "Timer off",
                });
              }}
            >
              {n ? n + " minutes" : "Off"}
            </button>
          ))}
      </dialog>
    </main>
  );
}
createRoot(document.getElementById("root")!).render(<App />);
