import { useState, useRef, type ReactNode } from "react";
import {
  AudioLines,
  Feather,
  Check,
  ChevronDown,
  Eye,
  EyeOff,
  RefreshCw,
  Search,
  Trash2,
  ArrowUpRight,
  LoaderCircle,
} from "lucide-react";
import { api } from "./call";
type Props = {
  provider: "google" | "nvidia";
  saved: boolean;
  writer: string;
  live: boolean;
  refresh: () => Promise<void>;
  testVoice: () => void;
  children?: ReactNode;
};
export function ProviderCard({
  provider,
  saved,
  writer,
  live,
  refresh,
  testVoice,
  children,
}: Props) {
  const google = provider === "google",
    brand = google ? "Gemini" : "NVIDIA";
  const [editing, edit] = useState(false),
    [visible, reveal] = useState(false),
    [confirm, ask] = useState(false),
    [busy, wait] = useState(""),
    [note, notify] = useState(""),
    [error, fail] = useState(""),
    [models, setModels] = useState<string[]>([]),
    [query, search] = useState(""),
    [expanded, expand] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const shown = !saved || editing;
  const matches = models.filter((m) =>
    m.toLowerCase().includes(query.trim().toLowerCase()),
  );
  function reset() {
    edit(false);
    ask(false);
    reveal(false);
    notify("");
    fail("");
    if (input.current) input.current.value = "";
  }
  async function run(op: string, value = "") {
    if (busy) return;
    wait(op);
    fail("");
    notify("");
    try {
      const result = await api(op, provider, value);
      if (op === "catalog") {
        setModels(result);
        expand(true);
        return;
      }
      if (op === "test") {
        notify("Inference succeeded with " + writer);
        return;
      }
      await refresh();
      reset();
      if (op === "key") {
        notify(
          google
            ? "Model metadata checked. Use the voice test to confirm Live access."
            : "Credential checked with " + result.checked,
        );
        if (!google) {
          setModels(result.models || []);
          search("");
          expand(true);
        }
      }
      if (op === "writer") {
        expand(false);
        search("");
        notify("NVIDIA model saved.");
      }
      if (op === "forget") {
        setModels([]);
        expand(false);
        notify("Key removed.");
      }
    } catch (e) {
      fail((e as Error).message);
      reveal(false);
    } finally {
      wait("");
    }
  }
  return (
    <section className="provider" aria-label={brand}>
      <div className="providerHead">
        <span className="emblem">{google ? <AudioLines /> : <Feather />}</span>
        <div>
          <h3>{brand}</h3>
          <small>{google ? "Live voice" : "Research, tasks & stories"}</small>
        </div>
        <span className={saved ? "badge saved" : "badge"}>
          {saved ? (
            <>
              <Check size={14} /> Key saved
            </>
          ) : (
            "No key"
          )}
        </span>
      </div>
      {shown ? (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void run("key", input.current?.value.trim());
          }}
        >
          <div className="keyLabel">
            <label htmlFor={provider + "-secret"}>
              {saved ? "New API key" : "API key"}
            </label>
            <a
              target="_blank"
              rel="noreferrer"
              href={
                google
                  ? "https://aistudio.google.com/apikey"
                  : "https://build.nvidia.com/settings/api-keys"
              }
            >
              Get a key <ArrowUpRight size={15} />
            </a>
          </div>
          <div className="entry">
            <input
              ref={input}
              id={provider + "-secret"}
              type={visible ? "text" : "password"}
              placeholder={"Paste " + brand + " key"}
              autoComplete="off"
              autoCapitalize="none"
              spellCheck={false}
              required
              minLength={8}
              maxLength={512}
              disabled={!!busy}
            />
            <button
              type="button"
              aria-label={(visible ? "Hide " : "Show ") + brand + " key"}
              onClick={() => reveal(!visible)}
            >
              {visible ? <EyeOff size={19} /> : <Eye size={19} />}
            </button>
          </div>
          {!google && (
            <small>
              Saving runs a one-token inference check using your writer or an
              available test model. This may use quota.
            </small>
          )}
          <div className="actions">
            <button className="saveKey" disabled={!!busy}>
              {busy === "key"
                ? "Checking…"
                : saved
                  ? "Check & replace"
                  : "Check & save"}
            </button>
            {saved && (
              <button type="button" disabled={!!busy} onClick={reset}>
                Cancel
              </button>
            )}
          </div>
        </form>
      ) : confirm ? (
        <div className="actions">
          <button
            className="danger"
            disabled={!!busy}
            onClick={() => run("forget")}
          >
            Remove {brand} key?
          </button>
          <button disabled={!!busy} onClick={reset}>
            Cancel
          </button>
        </div>
      ) : (
        <div className="actions secret">
          <span aria-label="Hidden key">•••• ••••</span>
          <button
            disabled={!!busy}
            onClick={() => {
              reset();
              edit(true);
            }}
          >
            Replace
          </button>
          <button
            aria-label={"Delete " + brand + " key"}
            disabled={!!busy}
            onClick={() => {
              reset();
              ask(true);
            }}
          >
            <Trash2 size={17} />
          </button>
        </div>
      )}
      {error && (
        <div className="providerError" role="alert">
          {error}
        </div>
      )}
      {note && (
        <div className="providerNote" role="status">
          {note}
        </div>
      )}
      <div className="modelLabel">
        {google ? "Voice model" : "NVIDIA model"}
      </div>
      {google ? (
        children
      ) : (
        <>
          <button
            className="choice"
            aria-expanded={expanded}
            disabled={!saved || !!busy || live}
            onClick={() => {
              if (expanded) expand(false);
              else if (models.length) expand(true);
              else void run("catalog");
            }}
          >
            <span>
              {busy === "writer"
                ? "Saving selection…"
                : busy === "catalog"
                  ? "Loading catalog…"
                  : writer || "Choose a model"}
            </span>
            <ChevronDown size={18} />
          </button>
          {expanded && saved && (
            <div className="picker">
              <div className="entry">
                <Search size={17} />
                <input
                  type="search"
                  aria-label="Search NVIDIA models"
                  placeholder="Search models"
                  value={query}
                  onChange={(e) => search(e.target.value)}
                />
                <button
                  aria-label="Refresh catalog"
                  disabled={!!busy}
                  onClick={() => run("catalog")}
                >
                  <RefreshCw size={17} />
                </button>
              </div>
              <small>
                {matches.length} of {models.length} models · Access varies
              </small>
              <div className="results">
                {matches.map((m) => (
                  <button
                    key={m}
                    disabled={!!busy || live}
                    aria-pressed={writer === m}
                    onClick={() => run("writer", m)}
                  >
                    <span>
                      {m}
                      <small>
                        {/embed/i.test(m)
                          ? "Embedding name"
                          : /rerank/i.test(m)
                            ? "Reranker name"
                            : /vision|vlm/i.test(m)
                              ? "Vision name"
                              : "Chat access unverified"}
                      </small>
                    </span>
                    {writer === m && <Check size={18} />}
                  </button>
                ))}
                {!matches.length && (
                  <small>No matches. Try another name.</small>
                )}
              </div>
            </div>
          )}
        </>
      )}
      {saved && (
        <button
          className="testKey"
          disabled={!!busy || live || (!google && !writer)}
          onClick={() => (google ? testVoice() : run("test"))}
        >
          {busy === "test" ? (
            <>
              <LoaderCircle size={16} />
              Testing…
            </>
          ) : google ? (
            "Test Live voice"
          ) : (
            "Test inference"
          )}
          <small>Uses quota</small>
        </button>
      )}
    </section>
  );
}
