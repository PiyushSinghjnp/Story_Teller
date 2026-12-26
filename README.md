# Katha

Personal online storytelling on Windows. Source, web assets and a release executable live in this folder. See [development status](DEVELOPMENT_STATUS.md), [test report](TEST_REPORT.md) and [provider checks](PROVIDERS.md) before relying on a story or duration.

## Launch on this laptop

From PowerShell, under the Windows account that owns the keys, run

```powershell
Set-Location D:\Story_App
.\Start.ps1
```

If the local script execution policy blocks startup, use the signed-in user's terminal to run the built executable directly with `& .\target\release\katha.exe`. Keep the terminal open. Visit http://localhost:9147 in current Edge or Chrome. Use localhost consistently, since 127.0.0.1 uses a different cookie. Press Ctrl+C in that terminal to stop. The listener is loopback only. No administrator, Docker, Redis, Python or GPU service is needed at runtime.

1. Open **Settings**. Direct localhost and 127.0.0.1 access now receives a session automatically. Anyone able to run a browser or program on this laptop can use Katha, including saved provider access. For a shared PC, set $env:KATHA_REQUIRE_PAIRING="1" before starting the service to require pairing for new local sessions. Use Settings → Paired devices to revoke existing sessions. Remote and forwarded requests still require a one-time code from the terminal or Settings → Paired devices. Keep the code private. Remote cookies expire after 30 days or when browser data is cleared.
2. In [Google AI Studio](https://aistudio.google.com/apikey), obtain a key for a project with Live access. Enter it under Gemini, then Check & save. Use Replace to change an existing key or the trash icon to remove it. The metadata call checks only the selected model. Test Live voice requests a brief sample through the same socket without microphone capture. This can use quota. No billing changes are made.
3. In [NVIDIA](https://build.nvidia.com/settings/api-keys), get a hosted API key. Check & save, then search the catalog and select a chat-capable writer with enough context for plans, sources and JSON output. Test inference explicitly. A public catalog may list inaccessible models or accept a bad key. Inference and Live access are separate.
4. Select Gemini Live 1 (default on setup and reset) or explicitly choose Gemini 4 Live. An invalid saved choice requires selection. Tap **Start Live Voice Call** and grant microphone permission. Ask naturally, for example “Katha, पाँच मिनट की एक नई रहस्यमयी कहानी सुनाओ।” Long factual and scripture requests depend on available evidence. No automatic voice switching.
5. Speak during playback, type using the keyboard control, mute or hang up. Application-level duplex means concurrent microphone capture and speaker playback with local attenuation. Provider turn-taking may cancel speech. Mute stops the input track. Unmute requests capture again. End call stops local playback and capture. Accepted writing continues, including possible NVIDIA costs. Cancel story in the call or History to halt future work. An already dispatched request may incur a charge.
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

The Rust workspace builds one server. main.rs binds and serves assets. routes.rs checks cookie, Host, Origin and a CSRF header or socket subprotocol. storage.rs owns pairing hashes, DPAPI, migrations, events and cursor operations. providers.rs handles metadata, catalog and hosted inference. protocol.rs builds the shared Gemini WebSocket messages. live.rs separates bounded media and control queues, the duplex session, tool dispatch, replay and resumption. jobs.rs owns recoverable writing and verification. research.rs pins each HTTPS destination to a public IPv4 address, blocks redirects and bounds response size. timing.rs compares transcripts, sizes upcoming sections and performs bounded waveform overlap-add off the async worker.

The AudioWorklet resamples capture into 20 ms 16 kHz PCM frames, mixes one queue of 24 kHz output at the browser rate and compares input with recent speaker reference. The call controller uses device timestamps or latency estimates to checkpoint rendered segments, separate from queued audio. Quick Start begins playback after buffering the opening. Precise Duration withholds script playback until rendering finishes. Each mode depends on the selected model returning the required tool calls. See DEVELOPMENT_STATUS.md for current limitations.


### Speaking over playback

Keep one Katha tab on the active audio device. The microphone stays active during narration until mute or hang-up. The browser requests echo cancellation and noise suppression with automatic gain control off, then subtracts estimated speaker leakage locally. The worklet ducks the speaker after two 20 ms speech frames and clears playback after seven sustained frames. Live stories use a 1.65 second startup buffer. The worklet can add 45 ms to existing quiet pauses to rebuild its lead. After a sustained interruption new replies wait for about 800 ms of quiet while capture continues. A room with strong reflections or a Bluetooth path with more than 400 ms delay may still produce echo. When switching devices, check the browser microphone selection. If the browser reports echo cancellation is unavailable, headphones will help.


### Find stories before choosing one

During a call ask “शिव पुराण की तीन कहानियों के नाम बताओ।” The live model can now call list_scripture_stories before any narration job exists. It receives a researched selection and can answer in Hindi, Hinglish or English. Tap the source link under the call state to search the retrieved page titles and inspect links. The spoken list is a selection. One story can span multiple chapters. Ask to hear a particular story after choosing one.

Scripture lists use the same web search as factual stories. The selected NVIDIA model summarizes available evidence. A listing does not start narration. Check the linked editions for exact chapter or verse references.


### Talking to Katha

Set both provider keys and select an NVIDIA model in Settings. Use Test inference before starting. Gemini is the voice. The Live instructions direct substantive questions, lookups, scripture selections and text tasks to the selected NVIDIA model. Conversation, clarification and playback controls stay with Gemini. Ask a question naturally, for example “चंद्रयान-3 के बारे में वेब पर खोजकर बताओ।” Tap Research sources for returned public links. Use Stop task to abandon a pending question. The provider may already have begun processing it.

For a story with no length, Katha should ask how many minutes. Reply naturally, for example “बीस मिनट में, थोड़ा धीरे।” A duration already in the request should be used immediately. The server requires 1–120 minutes within your configured maximum. Real stories, history and mythology use NVIDIA query planning, Rust retrieval and NVIDIA drafting and verification. Original fiction skips web research. The target WPM shown in calls is an estimate based on language, style, pace and duration. The writer budgets words using measured section audio and accounts for already drafted passages that have no measured audio yet. The voice model controls its actual rate. A generated story can finish early or late.

NVIDIA plans public search terms and receives excerpts for synthesis. Avoid dictating secrets. Katha sends public queries to DuckDuckGo HTML and, when results are sparse, Bing RSS, excludes Wikipedia and selects up to four distinct registrable domains. It attempts to read public HTTPS pages without cookies or redirects. When page text is unavailable it retains the search excerpt. News requests ask for a past-week filter, which upstream services may ignore. Check publication dates and follow source links for context. If fewer than two domains return usable excerpts, search reports a limitation. Search results can change, be blocked or be incomplete. No extra search key is required.



### Optional 20-minute live call check

This uses configured provider quota for a real-time session, including silent input. Run only when the server is idle, both keys are configured, Quick Start is selected, and the duration limit allows 20 minutes. From the project root in PowerShell with Katha running, use

```powershell
Set-Location web
$env:KATHA_LIVE_CHECK='yes'
try { node tests/live20.mjs } finally { Remove-Item Env:KATHA_LIVE_CHECK }
```

Headless Chromium uses a silent virtual input and muted device output. It types the Hindi Shiva Purana request through the keyboard sheet. It asks a question after five minutes of rendered narration, or at five minutes of wall time if writing failed or stalled. It sends a resume request only when playback and an answer occurred. The test ends at 20 minutes of connected test time, even if the story is incomplete. It removes the identified sample and revokes its own browser session. Console figures distinguish received story PCM, worklet playback, conversational audio, and the latency-adjusted section cursor. They cannot verify what a person heard, acoustic echo rejection, spoken interruptions or answer accuracy. A nonzero exit indicates an error or missed story checks. Because preparation and side conversations count toward the time limit, allow a separate longer run to evaluate the full ending.


### Interrupted narration and retry

Say “थोड़ा रुको” or ask a question. To continue, say “जहाँ रुके थे वहीं से आगे सुनाओ”. The application saves the latency-adjusted playback cursor. Migration 0005 adds storage for interrupted assistant audio and the aligned output transcript prefix. The private story database removes those fields after a complete reading or story deletion. They contain no microphone samples. Replay stays with the voice model that generated the audio.

With an aligned prefix, Katha replays only its unplayed samples and requests the remaining text. Word boundaries are approximate. When recovery is unavailable Katha discloses the section restart. A clearly missing ending gets one continuation attempt. An empty or implausibly short reading without a matching prefix gets one retry, then pauses if still unusable. Transcript matching cannot certify verbatim delivery or undo a mismatch already heard.

When a writer stops, open History and choose **Retry writing**. The selected writer must match the job and the time limit must cover the original request. Completed sections stay saved. Cancelled jobs cannot be requeued. Retrying may use quota.

### Live audio regression test

Use Windows with the release server idle, both providers configured and Quick Start selected. From the project root run the following. This spends real provider quota and can take over 15 minutes. Windows test speech supplies English requests through an in-memory virtual microphone. The selected Gemini model narrates in Hindi. Browser device output is muted.

```powershell
Set-Location web
$env:KATHA_LIVE_CHECK='yes'
try { node tests/live15.mjs } finally { Remove-Item Env:KATHA_LIVE_CHECK }
```

The normal mode starts a new story from a spoken request. The harness measures rendered PCM, checks question timing, compares interruption and resume positions, tracks transcript checks, and fails if a recovery prompt was necessary. The prepared-script variant in TEST_REPORT.md isolates audio delivery.
