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
