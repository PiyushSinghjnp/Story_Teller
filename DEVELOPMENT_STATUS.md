# Development status · 2026-12-26

The Windows build, local pairing, database, credential vault, UI and test harness run on this laptop. Live provider acceptance remains open. Opt-in provider tests used configured credentials through the vault. See TEST_REPORT.md for live results. The release binary contains no simulated provider.

## Implemented

- Single Axum executable with embedded Vite bundle, installable manifest, two icons, original landscape, audio-reactive canvas and accessible text states. The six original UI images remain untouched. No offline cache, download or export path.
- Secure pairing cookie, origin and custom-header checks, browser subprotocol check, device list and revocation. Only Gemini Live 1 and Gemini 4 Live pass voice selection. Per-model selection shares one documented Bidi protocol implementation. One concurrent voice connection per server. No second listening connection.
- Windows DPAPI replacement and deletion, separate Gemini metadata and NVIDIA catalog checks, explicit Live and inference tests. Browser receives presence flags only. Provider errors are classified without retaining response bodies.
- SQLite WAL, claim leases, section checkpoints, writer cancellation polling, role-separated model prompts, multi-domain web retrieval, evidence and claims in History, NVIDIA outline, section drafting and verification. The same saved writer is reused for a job. Requests and scripts survive a process restart. Story controls use actual tool calls.
- Continuous capture with echo cancellation and noise suppression, local reference comparison, energy-based ducking and interruption, one playback worklet, generation and sequence checks, output latency estimates, bookmarks, sleep timer, verbal controls, saved audio replay and bounded connection retries. Precise mode measures PCM, attempts one defective-section retry and uses bounded waveform overlap-add before replay. Saved PCM is restricted to its original selected model.

## Important gaps

- Live tests exercised Gemini 4 Live with NVIDIA Nemotron 3.5 Super VL. Both voice options passed simulated transport tests. Timing and transcript fidelity vary. Physical echo cancellation and device-specific behavior need separate testing.
- Retrieval uses two to four registrable domains with Wikipedia excluded. Search snippets and up to 3,200 characters of extracted page text per source may be incomplete. A matched quote checks text presence only. It cannot establish accuracy or editorial independence.
- The current unit of planning is approximately one minute. Writer adaptation uses completed audio samples and word counts when available. It can run farther ahead than two or three minutes, and the speed estimate is not yet personalized by language. Quick Start cannot retract audio already heard. Precise mode uses one retry on a mismatch and a 5% stretch bound. It lacks selective passage rewriting and robust handling of incomplete rendering across multiple calls. Duration, drift and omission targets remain unconfirmed.
- Verbal seek rounds relative time to sections. A saved matching segment supports sample offsets. Missing audio may require asking for a section restart. Browser progress uses measured durations when available and nominal preceding minutes otherwise, plus a latency-adjusted offset. It cannot prove sound reached the listener. Side questions have the in-session conversation and the most recent completed section through the source tool. Resume, replay and spoiler isolation during interruptions need real-call testing.
- The worklet uses browser echo cancellation, speaker alignment over 400 ms, two-path echo subtraction and residual energy thresholds. It cannot reliably distinguish a cough from a short command or quiet agreement. Automatic provider activity detection can still stop generation. Playback backlog is bounded but can grow beyond the desired short live buffer. Timing, jitter and cost telemetry are incomplete. Device changes produce a notice. Continuous background audio and microphone capture are unsupported.
- Session handles live only in memory. WebSocket recovery uses bounded retries. On a process restart or dropped browser socket the story checkpoint survives but a new conversation may be necessary. Writer failures stop and report errors. HTTP failures have no automatic quota-spending retry. Existing live tasks can retain a key until their call or job ends.
- Device pairing is for a single trusted household account. All paired devices can see the same history and administer settings. The maximum minutes setting limits one story. There is no reliable per-day spend cap or token accounting. Other platforms have only an in-memory development key store.



## Settings update

Direct, same-origin localhost and 127.0.0.1 browser sessions are issued automatically unless KATHA_REQUIRE_PAIRING is set. The session cookie, request origin checks, custom header and WebSocket protocol checks remain. This trusts local programs and browser users. Remote and forwarded requests require explicit pairing. On a shared laptop enable strict pairing before startup and revoke old sessions.

Gemini and NVIDIA each have a separate key editor. The visibility toggle only applies to newly entered text. Stored credentials are never sent back. NVIDIA returns the already fetched catalog after key submission. Model choices show selection and search, and inference remains a separate explicit test.

## Update · live list discovery

The initial no-provider status above is superseded for the scripture list request. A real typed Hindi request to Gemini 4 Live completed with online lookup and Hindi audio. See TEST_REPORT.md. This check did not cover physical microphone behavior, Gemini Live 1 or NVIDIA narration jobs.

## Delegation and pacing follow-up

The selected NVIDIA model now handles delegated tasks and scripture answers. An earlier live scripture test predates this change. MiniMax returned no response within both diagnostic deadlines. Check current model access before relying on delegated answers. The text model can be changed in Settings without changing Gemini. The server takes a new writer selection for new tasks, while previously accepted writing jobs keep their original model.

Timing estimates account for the selected language and pace, measured audio and unrendered words. The draft verifier may resize flexible sections. Spoken speed, provider tool use and exact duration remain model-dependent. The search scope and limits are documented in README.md.


The current Nemotron 3.5 Super VL selection completed one live Hindi story with cross-site retrieval. First narration latency and generated duration missed the Quick Start targets. See TEST_REPORT.md for the measured limits.

The writer assigns the opening, events and resolution to specific sections. It can attempt one revision per rejected draft, so extra NVIDIA requests may incur costs. The current implementation stops on repeated rejection. Verification of the revised opening alone does not establish delivery of a complete 20-minute story.

The prepared 15-minute narration check reached the ending on Gemini 4 Live with automatic section transitions. One passage failed transcript matching. Interrupted, incomplete sections can restart at the section boundary. On-demand fiction generation stopped after one passage in the separate test. See TEST_REPORT.md for timing, limitations and reproduction.


## Duplex review

The on-demand test demonstrated a single interruption, a reply after the question ended and a resume cursor within 185 ms of the pre-question sample. Startup, pacing and every-passage verification are still open. Later runs found separate writer issues. See TEST_REPORT.md for the build-by-build results. Incomplete readings have bounded recovery. Retry writing is available for failed jobs with the same selected model. A truncation retry can use additional quota. Credential and quota failures are never treated as a reason to change models.

## Spoken recovery follow-up

The session keeps the pending narration tool available across side conversations when the provider permits. Explicit resume tools take priority. A bounded, in-memory listener transcript can recover an unambiguous resume command on an open stream. Cancelled provider tool IDs are discarded. A silent script delivery is retried once before pausing. Quick Start fiction may use a locally checked opening from the outline response. That opening receives planning-time self-review and local structural checks, without a separate editor request. Other fiction drafts still require editorial approval. The four-minute live interruption case passed. The longer writer failure and startup latency require further live validation. See TEST_REPORT.md.

## 2026-12-27 web research

The selected NVIDIA writer plans terms, reviews public evidence, can refine the search once, and selects references by passage ID. Katha ranks paragraphs, reads related chapters, filters Wikipedia, labels excerpts and maps selected episodes to source entries. This is a bounded Rust workflow modeled on documented search techniques. It has no access to ChatGPT internal search services. Public results may be empty even for HTTP 200. Google Custom Search needs a separately configured existing search engine and appropriate key authorization. It was not exercised here. Do not assume Google or DuckDuckGo coverage.

## 2026-12-27 research reader

Implemented parallel Exa discovery, a temporary browser for script-driven pages, two levels of ranked chapter navigation, text PDF extraction with page numbers, and an overall page-reading deadline. The app still uses the selected NVIDIA writer and one Gemini Live session. No additional voice model, permanent browser profile or separate server is required. Search coverage depends on publisher access and available public search tools. The reader cannot unlock scanned, paywalled or challenge-protected sources.

## 2026-12-27 model-directed web research

The selected NVIDIA model chooses semantic or broad search, opens batches of pages and discovered links, evaluates excerpts, then selects read sources or reports insufficient support. The same agent handles factual story jobs and delegated web, news and scripture lookups. The previous fixed crawler and separate episode retry were removed. Rust bounds decisions, read time and destinations. The diagnostic panel records the chosen action categories. See README for limits and privacy. This is a custom read-only research agent with no desktop access or OpenMausBot dependency.

## 2026-12-27 automatic story workflow

The server now stores a typed brief, optional private document and assistant alignment markers in migration 0006. A supplied text overrides web research, and reading the actual wording requires explicit best-effort acceptance. The longer fiction opening goes through the editor. Selected NVIDIA research decisions receive public URLs and stable IDs. Before a factual outline, a separate coverage check identifies actual passages for the setup, actions, resolution and significance. Rust resolves editor citations and discards invented locators. A story can still fail if critical facts or narration cannot be verified. The queue allows a newer job to take priority after a saved section.

Current questions use bounded, observed script prefixes and earlier completed claims. A timing estimate can undercount recent words. Reconnecting to a resumable session preserves the original pending tool. A disconnected client can request its most recent active replay again. Fresh sessions cannot manufacture pending provider calls. Relative seek uses measured audio lengths where known and nominal lengths for future sections. If the saved prefix and script cannot be aligned, exact recovery cannot be promised.

Review TEST_REPORT.md for the live attempts and unresolved long-form issues. Browser audio timing is an estimate. Physical room echo, external devices and iPhone behavior still require device testing.

## Narration recovery after the ten-minute failure

Rust now splits scripts on word and sentence boundaries in src/delivery.rs. A provider turn is a bounded portion of a section. SQLite stores the actual remaining words in migration 0007. Server and browser use 24 kHz section offsets. Normal cursor writes only move forward, while a deliberate seek or bookmark permits repositioning. Playback reports remain estimates of device output. Speech alignment depends on the timing and accuracy of Gemini output transcription.

The server checks the incoming transcript before releasing a passage and as it continues. When it detects a jump, it withholds unsent audio and requests the remaining text. It cannot undo audio already heard. A silent delivery gets bounded retries on the current streaming function. After unrelated output the controller can ask for a fresh next_section tool, retaining the original call until a replacement is received. A resumable provider connection may be restored after repeated failure. Persistent failure pauses with a notice. The app never substitutes another voice.

An explicit story-context question can use the parked streaming function to deliver the selected NVIDIA writer's answer. Context includes the heard opening and up to five recent heard sections. Ambiguous requests still depend on Gemini tool selection. The microphone route depends on receiving a completed input transcript or a provider tool call. No physical-device guarantees are implied.
