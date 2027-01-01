# Katha

Personal online storytelling on Windows. Source, web assets and a release executable live in this folder. See [development status](DEVELOPMENT_STATUS.md), [test report](TEST_REPORT.md) and [provider checks](PROVIDERS.md) before relying on a story or duration.

## Launch on this laptop

From PowerShell, under the Windows account that owns the keys, run

```powershell
Set-Location D:\Story_App
.\Start.ps1
```

If the local script execution policy blocks startup, use the signed-in user's terminal to run the built executable directly with `& .\target\release\katha.exe`. Keep the terminal open. Visit http://localhost:9147 in current Edge or Chrome. Use localhost consistently, since 127.0.0.1 uses a different cookie. Press Ctrl+C in that terminal to stop. The listener is loopback only. Set KATHA_PORT before launch to override 9147. The Playwright suite uses port 0 to request its own available port. No administrator, Docker, Redis, Python or GPU service is needed at runtime.

1. Open **Settings**. Direct localhost and 127.0.0.1 access now receives a session automatically. Anyone able to run a browser or program on this laptop can use Katha, including saved provider access. For a shared PC, set $env:KATHA_REQUIRE_PAIRING="1" before starting the service to require pairing for new local sessions. Use Settings → Paired devices to revoke existing sessions. Remote and forwarded requests still require a one-time code from the terminal or Settings → Paired devices. Keep the code private. Remote cookies expire after 30 days or when browser data is cleared.
2. In [Google AI Studio](https://aistudio.google.com/apikey), obtain a key for a project with Live access. Enter it under Gemini, then Check & save. Use Replace to change an existing key or the trash icon to remove it. The metadata call checks only the selected model. Test Live voice requests a brief sample through the same socket without microphone capture. This can use quota. No billing changes are made.
3. In [NVIDIA](https://build.nvidia.com/settings/api-keys), get a hosted API key. Check & save runs a one-token inference check before storing the key. This can use quota. Then search the catalog and select a chat-capable writer with enough context for plans, sources and JSON output. Test inference explicitly. A public catalog may list inaccessible models or accept a bad key. Inference and Live access are separate.
4. Select Gemini Live 1 (default on setup and reset) or explicitly choose Gemini 4 Live. An invalid saved choice requires selection. Tap **Start Live Voice Call** and grant microphone permission. Ask naturally, for example “Katha, पाँच मिनट की एक नई रहस्यमयी कहानी सुनाओ।” Long factual and scripture requests depend on available evidence. No automatic voice switching.
5. New stories default to **Continuous** in Settings → Story preferences → Playback. Allow time for writing and for the selected voice to record and check all passages. This can take as long as the story or longer. Keep the call open during preparation. Playback starts automatically. Say “pause” or “रुको” to pause and “continue” or “आगे सुनाओ” to resume. The pause and resume buttons also work during Continuous playback. Mute stops the microphone while the story keeps playing. Unmute restores voice control. End call stops local playback and capture. Accepted writing continues, including possible NVIDIA costs. Cancel story in the call or History to halt future work. An already dispatched request may incur a charge.
6. History includes saved scripts' job status, bookmarks, replay, sources and deletion. Delete individual stories to remove their scripts, source data and saved audio from active storage. Account-wide style, duration cap, timing and model preferences are in Settings. Clear the event history separately. Replace a key by saving a new one. End active calls and cancel pending work before key deletion because active tasks may already have a credential in memory.

## Build and development

Install Node 22.12 or newer with npm, stable Rust with rustfmt and Clippy, and a native linker. This machine uses Node 24, stable x86_64-pc-windows-gnu and the existing x86_64-w64-mingw32 GCC in C:\MinGW\bin. Rust was installed under the user profile without editing the global PATH. On a fresh Windows install use [rustup](https://rustup.rs/) and the matching toolchain, e.g. MSVC with Visual Studio C++ Build Tools and Windows SDK. Do not mix 32-bit GCC with 64-bit Rust.

```powershell
Set-Location D:\Story_App
$env:Path="$HOME\.cargo\bin;$env:Path"
.\Setup.ps1
.\Start.ps1
```

Setup installs locked web dependencies, builds Vite, then builds the release executable with embedded assets. Run Setup again after source changes. Dev.ps1 builds the web client, then runs Cargo using a separate %LOCALAPPDATA%\Katha-dev database on the same port. Stop the release instance first. In debug, embedded-file lookups can depend on the build directory. Test commands are in TEST_REPORT.md.

SQLx applies migrations automatically when the server starts. SQLite uses WAL, foreign keys and leases. Default Windows state is %LOCALAPPDATA%\Katha. KATHA_DATA can override this with a private absolute directory. Back up only while stopped. Database contents include story prompts, drafts, source excerpts, cursor, model preferences and matching story audio, potentially several hundred MB per long story. They are private to the Windows profile and are not encrypted by this app. DPAPI CurrentUser protects the two key files using Windows PowerShell through standard input. No provider key is stored in the client. On non-Windows development hosts keys stay process-local and must be re-entered after restart. Protect the account and use disk encryption. Deletion is logical and does not erase backups or guarantee forensic removal.

## Private iPhone access

Keep Windows awake, plugged in, connected to Tailscale and running Katha. Use the same private tailnet on the iPhone. Restrict tailnet grants to your devices. Check existing Serve routes first. The previously configured 8443 route is for another service. The following uses a free 443 route only. If 443 is already in use choose a different free HTTPS port and include it in the origin. Do not reset the Serve configuration or enable Funnel.

```powershell
tailscale serve status
$dns=(tailscale status --json | ConvertFrom-Json).Self.DNSName.TrimEnd('.')
tailscale serve --bg --https=443 http://127.0.0.1:9147
tailscale serve status
.\Start.ps1 -Origin "https://$dns"
```

Use the HTTPS address printed by Serve, with no path in the configured origin. Enable private tailnet HTTPS if required and approved in the tailnet. See [Serve CLI](https://tailscale.com/kb/1242/tailscale-serve). No inbound Windows Firewall rule for 9147 and no router forwarding are required. Do not bind the backend to the LAN. If pairing fails with 403, check the exact host, HTTPS origin and proxy Host preservation. Keep the local server terminal open. To retire only this new route, use `tailscale serve --https=443 off` after checking its ownership.

In Safari, open the private address, pair, use Share → Add to Home Screen, and allow microphone access after tapping Start. A standalone app can require separate pairing. Keep the app foregrounded and the screen unlocked. iOS may suspend Web Audio during calls, device changes, backgrounding or sleep. Check the muted state and unmute or reconnect after returning. Use headphones to reduce echo. A laptop going to sleep disconnects calls and suspends writing. No service worker, offline mode, exported audio or permanent device media library is provided.

## Architecture

The Rust workspace builds one server. main.rs binds and serves assets. routes.rs checks cookie, Host, Origin and a CSRF header or socket subprotocol. storage.rs owns pairing hashes, DPAPI, migrations, events and cursor operations. providers.rs handles metadata, catalog and hosted inference. protocol.rs builds the shared Gemini WebSocket messages. live.rs separates bounded media and control queues, the duplex session, tool dispatch, replay and resumption. jobs.rs owns recoverable writing and verification. research.rs pins each HTTPS destination to a public IPv4 or IPv6 address and bounds response size. Publisher pages can follow up to four HTTPS redirects within the same registrable domain. Each hop gets a fresh address check. Browser subresources cannot redirect. timing.rs compares transcripts, sizes upcoming sections and performs bounded waveform overlap-add off the async worker.

The AudioWorklet resamples capture into 20 ms 16 kHz PCM frames, mixes one queue of 24 kHz output at the browser rate and compares input with recent speaker reference. The call controller uses device timestamps or latency estimates to checkpoint rendered segments, separate from queued audio. Continuous pre-renders the approved manuscript, checks all recordings and buffers about 20 seconds of playback ahead of the device. A bounded tempo adjustment helps match the requested length. Duration remains approximate. Quick Start streams the approved text as it is spoken and can have gaps during recovery. Precise Duration checks timing before playback and may ask for acceptance. Each mode depends on the selected model returning the required tool calls. See DEVELOPMENT_STATUS.md for current limitations.


### Speaking over playback

Keep one Katha tab on the active audio device. The microphone stays active during narration until mute or hang-up. The browser requests echo cancellation and noise suppression with automatic gain control off, then subtracts estimated speaker leakage locally. During Continuous playback, microphone level alone cannot clear or mute narration. The selected voice service recognizes requests, so voice controls have recognition latency. During a voice service outage the local playback buttons can pause and resume a fully prepared recording. A brief browser disconnect can use the audio already queued on the device. Keep Katha running and the audio device awake. In Quick Start and ordinary conversation the worklet ducks the speaker after two 20 ms speech frames and clears playback after seven sustained frames. Live stories use up to a 1.15 second startup buffer. The worklet can add 45 ms to existing quiet pauses to rebuild its lead. After a sustained interruption new replies wait for about 800 ms of quiet while capture continues. A room with strong reflections or a Bluetooth path with more than 400 ms delay may still produce echo. When switching devices, check the browser microphone selection. If the browser reports echo cancellation is unavailable, headphones will help.


### Find stories before choosing one

During a call ask “शिव पुराण की तीन कहानियों के नाम बताओ।” The live model can now call list_scripture_stories before any narration job exists. It receives a researched selection and can answer in Hindi, Hinglish or English. Tap the source link under the call state to search the retrieved page titles and inspect links. The spoken list is a selection. One story can span multiple chapters. Ask to hear a particular story after choosing one.

Scripture lists use the same web search as factual stories. The selected NVIDIA model summarizes available evidence. A listing does not start narration. Check the linked editions for exact chapter or verse references.


### Talking to Katha

Set both provider keys and select an NVIDIA model in Settings. Use Test inference before starting. Gemini is the voice. The Live instructions direct substantive questions, lookups, scripture selections and text tasks to the selected NVIDIA model. Conversation, clarification and playback controls stay with Gemini. Ask a question naturally, for example “चंद्रयान-3 के बारे में वेब पर खोजकर बताओ।” Tap Research sources for returned public links. Use Stop task to abandon a pending question. The provider may already have begun processing it.

For a story with no length, Katha should ask how many minutes. Reply naturally, for example “बीस मिनट में, थोड़ा धीरे।” A duration already in the request should be used immediately. The server requires 1–120 minutes within your configured maximum. Real stories, history and mythology use NVIDIA query planning, Rust retrieval and NVIDIA drafting and verification. Original fiction skips web research. The target WPM shown in calls is an estimate based on language, style, pace and duration. For new stories the writer prepares one complete manuscript before playback, using verified audio from similar prior readings when available to estimate speaking speed. It reviews the complete text for continuity, repetition, and source coverage before saving all playback passages together. Longer manuscripts or short and truncated responses may require coordinated drafts. Allow extra preparation time. Playback of approved scripts uses Gemini without additional NVIDIA writing calls. Older jobs with previously published passages keep their original workflow. The voice model controls its actual rate. A generated story can finish early or late.

### Agent-directed research

The selected NVIDIA model chooses each action for web questions, news, scripture lists and factual stories. Gemini handles the conversation. Original fiction, playback controls and questions about events already heard skip web research.

1. The first decision uses the request to form a public query. Avoid dictating secrets. Later decisions use that query as the goal, the task type, requested duration or count, and public observations. The original request is kept out of those decisions.
2. The model chooses semantic discovery through [Exa MCP](https://exa.ai/mcp) or broad discovery through Google HTML, Bing RSS and DuckDuckGo HTML, with Yahoo Japan for sparse results. Set `$env:KATHA_EXA='0'` before launch to route every search to broad discovery. No additional search key is required. Wikipedia is excluded.
3. The agent sees candidate IDs, publishers, titles and excerpts. It can open up to four IDs together. Rust retrieves the selected public pages and returns ranked passages and same-publisher links with fresh IDs. The agent can follow links across successive steps, change terms or switch search tools. It cannot supply arbitrary URLs, execute shell commands or use a logged-in browser.
4. The model selects up to five successfully read sources for writing. Search snippets and unreadable pages cannot be selected. A missing or invalid selection stops the task with an explanation. Readability does not guarantee factual accuracy. Check the returned source links and dates.

By default each research attempt permits ten decisions including the final source selection, three searches, nine page opens and 75 seconds of research. An interrupted writer can resume from pages opened within the last 30 minutes, retaining the search and page counts. When a short retelling lacks detail for the requested duration, the writer can look for a fuller account once. A page has 14 seconds. Checking the saved pages for a story is a separate writer step with a 180-second limit for the two checks together. It cannot extend the time for fetching more pages. Writing and speech take additional time. A factual story also undergoes a separate coverage review at source selection. Each decision uses NVIDIA inference and a truncated response can require a retry. Use Stop task for a pending lookup or Cancel Story for a writing job. Diagnostics records action types without queries, page text or URLs.

### Reading JavaScript and PDF sources

When HTML contains scripts but little readable text, Katha can start one hidden browser per research request. It uses an installed Edge or Chrome browser with a fresh temporary profile. A Chromium debugging endpoint on a random loopback port exists only for this task. Never expose that endpoint. The reader permits bounded same-origin script, style and data requests through Rust, scrolls once, and reads the accessibility tree. It does not use your personal browser, submit forms or solve challenges. Cross-site content, sign-ins, image-only pages and some dynamic sites may be unavailable. The browser has an 11-second limit. Set `$env:KATHA_BROWSER='0'` before launch to disable it. Restart Katha after changing either setting.

PDF sources with a text layer and an application/pdf response can be read up to 12 MB. A child of the same executable reads from a pipe, with a seven-second timeout and a Windows process memory limit of 384 MiB. Excerpts include PDF page numbers, which may differ from printed page numbers. Output is limited to the first 300 pages and 2 MB of extracted data. No OCR, password unlocking or document downloads are offered. A blocked or unreadable document cannot be selected as evidence.

### Optional Google API

No additional key is required for public search. Existing Google Custom Search JSON API customers with an authorized Google key already in Katha may optionally set `$env:KATHA_GOOGLE_CX='your-search-engine-id'` before starting the service. Only use this if your project already has access and you accept its quota usage. This adds one API request per broad search using the Google key from the vault. It does not activate billing. Google has [closed this API to new customers](https://developers.google.com/custom-search/v1/overview) and lists January 1, 2027 as the transition deadline. Leave the variable unset otherwise.



### Optional 20-minute live call check

This uses configured provider quota for a real-time session, including silent input. Run only when the server is idle, both keys are configured, Quick Start is selected, and the duration limit allows 20 minutes. From the project root in PowerShell with Katha running, use

```powershell
Set-Location web
$env:KATHA_LIVE_CHECK='yes'
try { node tests/live20.mjs } finally { Remove-Item Env:KATHA_LIVE_CHECK }
```

Headless Chromium uses silent virtual input and muted output. The test types the Hindi request, waits for five minutes of rendered story audio, asks a Hindi question, then requests resume in Hinglish after a reply. The run stops on completion, writer failure, a prolonged stall, disconnection or the preparation and playback time limit for the requested duration. It attempts to remove only the identified sample and revoke its own browser session. Reports distinguish received PCM, rendered samples and the latency-adjusted cursor. A transcript keyword check cannot prove that an answer is accurate. No acoustic response is measured. Use `node tests/live20.mjs --fiction` for the one-minute original bedtime case. The test fails when timing or verification checks miss the requested targets.

For an uninterrupted test with real providers, set Playback to Continuous. In the same opt-in test environment, run `node tests/live20.mjs --long-fiction` for a new 20-minute Hindi story. To check a reading of your own authorized text, set `KATHA_TEST_DOCUMENT` to its UTF-8 file path and run `node tests/live20.mjs --read-test-document`. Use `--spoken` with `KATHA_PAUSE_WAV` and `KATHA_RESUME_WAV` pointing to voice command files for the one-minute pause test. These checks use provider quota. Set `KATHA_PORT` to the active server port if you changed it from 9147.

To test recording and playback separately from writing, use an isolated test profile with a uniquely titled, unplayed 20-minute Continuous story, a reviewed manuscript and at least one section left to record. Set `KATHA_TEST_JOB` to its job ID and run `node tests/live20.mjs --saved-fiction`. The test opens **Prepare audio** or **Resume recording** in History and uses the selected Gemini model. It keeps the story and recording, advances the listening position and checks that no new job was submitted. This mode uses Gemini quota and does not require another NVIDIA writing request.

For researched stories the same opt-in Chromium test also accepts the following options.

| Option | Action |
| --- | --- |
| `--four` | Submit a four-minute Hindi retelling and check the sources and complete playback. |
| `--true-story` | Submit a new 20-minute Hindi biography request. |
| `--saved-researched` | Record and listen to a reviewed, unplayed story identified by `KATHA_TEST_JOB`. |
| `--retry-researched` | Select an unpublished failed job by `KATHA_TEST_JOB`, retry writing in History and follow it through the ending. |

Use an isolated profile for History tests. Add `--four` to either History option for a four-minute job. These tests advance the cursor and keep the story. The harness checks for one ending, ordered sections, complete pre-recording, measured playback time, continuity of the sample positions and verifiable source passages.

### Interrupted narration and retry

Say “थोड़ा रुको” or ask a question. To continue, say “जहाँ रुके थे वहीं से आगे सुनाओ”. The application saves the latency-adjusted playback cursor. Migration 0005 adds storage for interrupted assistant audio and the aligned output transcript prefix. The private story database removes those fields after a complete reading or story deletion. They contain no microphone samples. Replay stays with the voice model that generated the audio.

With an aligned prefix, Katha replays only its unplayed samples and requests the remaining text. Word boundaries are approximate. When recovery is unavailable Katha discloses the section restart. A clearly missing ending gets one continuation attempt. An empty or implausibly short reading without a matching prefix gets one retry, then pauses if still unusable. Transcript matching cannot certify verbatim delivery or undo a mismatch already heard.

For a Continuous story, History distinguishes writing from recording and listening. **Resume preparation** rejoins a queued or writing story, even before any sections have been published. **Prepare audio** records the reviewed story. **Resume recording** reuses verified sections for the selected voice. Playback starts automatically once all sections are verified. **Resume** continues from the last heard position, and **Play again** starts a finished story from the beginning.

When a writer stops, open History and choose **Retry writing**. The selected writer must match the job and the time limit must cover the original request. Completed sections stay saved. Cancelled jobs cannot be requeued. Retrying may use quota.

### Live audio regression test

Use Windows with the release server idle, both providers configured and Quick Start selected. From the project root run the following. This spends real provider quota and can take over 15 minutes. Windows test speech supplies English requests through an in-memory virtual microphone. The selected Gemini model narrates in Hindi. Browser device output is muted.

```powershell
Set-Location web
$env:KATHA_LIVE_CHECK='yes'
try { node tests/live15.mjs } finally { Remove-Item Env:KATHA_LIVE_CHECK }
```

The normal mode starts a new story from a spoken request. The harness measures rendered PCM, checks question timing, compares interruption and resume positions, tracks transcript checks, and fails if a recovery prompt was necessary. The prepared-script variant in TEST_REPORT.md isolates audio delivery.

## Story workflow and private text

During an unmuted call the worklet keeps sampling speech while it renders the selected Gemini voice. The browser reports a latency-adjusted section and sample position. Katha stores output transcript alignment markers and per-section progress, so an interrupted question can include part of the current section. The mapping is approximate. Sections without playback observations are excluded. Script verification compares the provider transcript with the intended text and tolerates isolated transcription variations.

Gemini passes source, kind, language, style, audience, pace and constraints when known. A story job keeps these preferences and the writer selected at acceptance. Original fiction bypasses web retrieval. For a longer factual story NVIDIA builds a timeline, writes the scenes in order, checks the evidence and reviews the whole manuscript before any section can play. Rust validates citations against the retrieved passages. The Sources sheet shows the edition label, excerpt and validated locator where available. The checks can miss factual or interpretive errors.

To provide your own material, open Keyboard during a call, expand Use my own text and paste text or choose a UTF-8 .txt or .md file. Enter the instruction and duration in Message. The limit is 48,000 UTF-8 bytes. Retellings use the selected writer and skip web search. For a reading, select both the word-for-word option and the best-effort consent box. Rust preserves the words without sending them through the rewriting step. Allow sufficient time, at most 220 words per requested minute. The selected Live model can still omit or change words. Exact timing and verbatim speech cannot be guaranteed. Delete the history item to remove its reference, scripts, notes and cached audio from the application database.

### Research settings

Optional PowerShell environment variables take effect at startup. Limits apply per task. Values outside the range are clamped.

| Variable | Default | Range |
| --- | --- | --- |
| KATHA_AGENT_STEPS | 10 | 3–12 |
| KATHA_SEARCHES | 3 | 1–6 |
| KATHA_PAGES | 9 | 1–16 |
| KATHA_RESEARCH_SECONDS | 75 | 5–85 |
| KATHA_FETCH_SECONDS | 14 | 2–20 |
| KATHA_FETCH_CONCURRENCY | 4 | 1–4 |
| KATHA_SEARCH_RETRIES | 1 | 0–2 |

An empty search can be retried within the same deadline. Search tools can contact multiple public services. Provider time, writing and audio generation add latency. Do not dictate confidential terms for public searches.
