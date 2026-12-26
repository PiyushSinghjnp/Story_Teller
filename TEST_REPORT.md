# Test report · 2026-12-26

Local Windows host, stable Rust 1.101.0 for x86_64-pc-windows-gnu, Node 24, SQLite WAL, Playwright Chromium headless. No API credentials, paid traffic, physical microphone/speaker loop, iPhone or tailnet proxy change. Original reference files preserved.

## Reproduction

Stop the local Katha instance before the release build and Playwright suite. The browser suite starts a temporary isolated data directory and binds port 9147. Do not run it while using a personal call.

```powershell
Set-Location D:\Story_App
$env:Path="$HOME\.cargo\bin;$env:Path"
.\Setup.ps1
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo test --test research -- --ignored
Set-Location web
npx.cmd playwright install chromium
npx.cmd prettier --check src public/audio.js tests
npm.cmd run lint
npm.cmd test
npm.cmd run build
npm.cmd run e2e
```

For the standalone recovery check, start the installed app in another terminal, then run `node tests/recovery.mjs` in web. It intercepts API and socket traffic in its own browser context. No mock is enabled by the packaged application.

| Check | Result |
|---|---|
| Setup.ps1 | npm ci installed 132 packages, npm reported zero known vulnerabilities. ESLint 9 deprecation and esbuild install-script policy warnings. Vite built despite dependency use-client directive warnings. Locked Cargo release build succeeded. |
| Rust formatting and strict Clippy | Passed after correcting assignment spacing and switching to as_chunks. |
| Rust suite | 8 passed. Includes voice allowlist and setup, HTTP classification, transcript checks, stretching tail, DPAPI round-trip/replacement/deletion, WAL reopen and claim recovery, duplicate handoff and cancellation, scripted replay and model isolation, shared duplex fixture matrix. |
| External retrieval | 1 passed separately. The public Wikipedia query for Shiva Purana returned an article link. No source-specific accuracy claim. |
| TypeScript, ESLint, Prettier | Passed. Fixed a prefer-const issue in the orb. |
| AudioWorklet in Node VM | 5 passed. Final suite about 61 seconds wall time. |
| Playwright against packaged release | 3 passed in 9.7 seconds. Pair, origin rejection, invalid selection, malformed key, model persistence across restart, reset and revocation. Browser denial before socket. Synthetic capture during fixture output, mute and hang-up. |
| Production launcher | Start.ps1 bound 127.0.0.1:9147 only. Startup created SQLite, WAL and shared-memory files. Home, manifest, worklet and 192 px icon each returned HTTP 200. |
| Recovery harness | Passed for both IDs with simulated devicechange, stale audio and socket reconnect. No physical route change. |

An initial test hit Windows sharing violation 32 while disposing of the temporary SQLite file. A bounded wait for handle release corrected the cleanup. DPAPI was tested with disposable random values under the current user. A real provider credential was never saved. SQLite reopen was tested independently of vault decryption.

## Evidence and timing

- Synthetic 44.1 and 48 kHz clocks each produced 50 capture frames per second. A 440 Hz output fixture stayed within two cycles over one second, below 0.5 peak. The synthetic correlated reference did not trip a stop. Distinct near-end energy during playback brought gain below 0.25 by 80 ms, then emptied the queue by 280 ms. A 75 ms burst recovered above 0.95 after 150 ms. These are simulated processor times. Hardware onset-to-ear latency is unknown.
- A 20-minute accelerated PCM test rendered 28,800,000 story samples at 24 kHz with a one-second synthetic non-story segment at five minutes. It checked the last sample of every segment and a separate one-minute PCM fixture. The test contains no intelligible speech. The separate Rust test uses short Hindi strings, a source question about Brahma and Vishnu, “Okay, अब जहाँ रुके थे वहीं से continue करो।” and an ending marker. It resumes the saved section at offset 2,400. This tests tool dispatch and storage, without natural language recognition. It is not a complete narrated Shiva story or original fictional production.
- The in-memory WebSocket peer sees mic bytes while output is active and while a delayed tool is waiting. It issues duplicate tools, an interruption, a resumable handle and GoAway. Chromium uses an artificial track and fixture audio in real browser time. No acoustic listening measurement follows from either test.

| Model | Hindi | Hinglish | English |
|---|---|---|---|
| Gemini Live 1 | Rust fixture passed | Rust fixture passed | Rust fixture passed |
| Gemini 4 Live | Rust fixture passed | Rust fixture passed | Rust fixture passed |

All six live-language cases are **unrun**. The acoustic matrix remains unmeasured for quiet agreement, short stop, overlap becoming a question, cough, loudspeaker echo, soft speech, first-syllable loss, actual Bluetooth rerouting and cancellation during pending NVIDIA inference. No live false-stop or missed-interruption rate is available.

| Acceptance target | Result |
|---|---|
| Local attenuation under 200 ms | Synthetic gain assertion passed. Physical latency unknown. |
| Acknowledgement under 2 seconds, first narration under 15 seconds | Unmeasured, including provider delay |
| Gaps under 150 ms, resume error under 500 ms | Unmeasured in real playback |
| Quick Start within 10%, Precise within 2% | No end-to-end duration result. Unit-tested stretch length and tail only. |
| Actual listened time, drift, ending coverage | No physical or real-provider measurement |

## Remaining field procedure

Use explicit quota authorization before each provider run. Select each voice and one verified NVIDIA writer. Repeat in all three languages on laptop speakers and then headphones. Ask for a 20-minute Shiva Purana story, interrupt at five measured listening minutes with “हाँ, लेकिन रुको, ये कौन था?” and ask about Brahma and Vishnu. Resume with the Hinglish phrase above. Compare audible position and ending against the saved sections. Repeat with a new original fictional story. Check short “रुको”, quiet “हम्म”, cough, soft speech over playback, device switch, muted permission loss, lock/unlock, network drop, laptop wake, restart and cancellation while writing. Record onset, attenuation, first audible acknowledgement, first narration, gaps, provider waits, resume offset, false stops, missed stops, syllable loss and final audible duration using an independent clock. No physical measurements are inferred from buffer sizes.


## Duplex update · 2026-12-26

The earlier results above describe the first build. The updated release passed cargo fmt, cargo test (8), cargo clippy --all-targets -- -D warnings, cargo build --release --locked, npm.cmd run lint, npm.cmd run build, npm.cmd test (8) and npm.cmd run e2e (3). The public retrieval test was outside this change. The idle server was restarted for Windows executable replacement.

New regressions initially failed on the original implementation. The Rust test simulates a provider interruption racing the browser cut, verifies the next answer arrives, closes an outstanding next_section silently and rejects late audio on a client-first interruption. Audio tests simulate a delayed speaker and secondary reflection at three delays, check residual RMS under 0.004, preserve a soft independent signal at onset and reject a stale generation. Local gain and cut thresholds are 40 and 140 ms of sustained detected speech. They are not physical latency measurements.

With the upgraded server running, run node tests/overlap.mjs and node tests/recovery.mjs from web. Both passed for both model IDs. The overlap harness uses Chromium Web Audio, an oscillator, synthetic playback and a fixture socket to check continued microphone traffic, a local interruption, stale rejection and subsequent reply. No live model, room acoustics or real speech quality was measured. A prior writer network timeout was visible in diagnostics. Failure feedback has been added, but NVIDIA connectivity was not retested.

## Settings and automatic local sessions

The browser suite now has five cases. The strict-pairing case launches the server with KATHA_REQUIRE_PAIRING=1. The new localhost case starts with an empty cookie jar, checks rejection of forwarded and untrusted requests, changes the voice and reloads. The 393 x 852 browser case covers password visibility, invalid entry, explicit save, NVIDIA search, selection, and confirmed deletion using fixture provider responses. No personal key was entered or modified by these tests. Run npm.cmd run e2e from web with the service stopped.

## Scripture lookup follow-up · 2026-12-26

This supersedes the initial no-provider-run status for this specific use case. A real Gemini 4 Live session against the packaged server accepted a typed Hindi request for three Shiva Purana story names. It called the new lookup, received a Wisdom Library chapter selection and returned a Hindi voice response naming three episodes. 464 chapter links were returned to the test client. First PCM after lookup arrived 3,037 ms from request submission. Total generated response audio was 12.64 seconds. The test examined the provider output transcript in memory. No microphone input or physical speaker measurement. No other model tested live. Reproduction uses web/tests/live-check.mjs with KATHA_LIVE_CHECK=yes only when a quota-consuming call is intended.

Cargo tests passed. Both ignored network tests passed separately. Observed index link counts were Shiva Purana 464, Ramayana 653, Mahabharata 70, Bhagavata Purana 353, Vishnu Purana 125 and Devi Bhagavata Purana 318. These are retrieved heading counts, not distinct stories. Strict Clippy, web lint, production builds and five Playwright tests passed.

## Live delegation and timing

The local build now declares general tasks, source-grounded questions, scripture discovery, stop-task and narration tools on the shared voice transport. For a real typed Hindi Chandrayaan question the Gemini 4 Live session delegated to minimaxai/minimax-m3.1-flash. The NVIDIA request hit the original diagnostic 90 s deadline before returning an answer. A separate small direct streaming calculation against the same saved selection timed out waiting for a response at 115 s. Neither test reported exhausted quota. The GDELT probe returned HTTP 429 independently of NVIDIA. A second Gemini 4 Live check verified that an unspecified-length story prompted a duration question before any writing job. No physical mic test or successful live WPM measurement is inferred.

The updated binaries passed cargo fmt --check, cargo test (12 binary and 2 integration test passes including shared tests), strict Clippy, frontend ESLint and production build, cargo build --release --locked, five Playwright scenarios, and the standalone overlap checks with both fixture models. Tests cover stream parsing, search input checks, missing duration, stale audio, double counting and measured-rate corrections. Public network and paid live tests remain opt-in.

With the local server idle and after authorizing quota, set $env:KATHA_LIVE_CHECK='yes' in PowerShell. From web run node tests/delegation.mjs to exercise web research or add --ask for the duration question only. The --story option requests a one-minute sample and can use multiple hosted requests. In the project root cargo test --bin katha selected_inference -- --ignored performs a minimal streamed NVIDIA test with the saved user selection.

### Multi-site search and Nemotron on 2026-12-26

The initial DuckDuckGo-only check returned too few sources. After adding Bing RSS fallback, cargo test --test research --locked -- --ignored --nocapture passed with four publisher domains each for Chandrayaan-3 and Shiva Purana. Two per query provided page text and two provided search excerpts. Wikipedia was excluded. cargo fmt --check, cargo clippy --all-targets --locked -- -D warnings, cargo test --locked (14 binary plus 2 integration passes, 2 opt-in tests skipped) and cargo build --release --locked passed. Start.ps1 returned HTTP 200 locally.

With the saved NVIDIA Nemotron 3.5 Super VL selection and Gemini 4 Live, the earlier standalone typed Hindi web question generated its first answer audio at 8.943 s using the previous search implementation. The old story outline failed its evidence check. After switching retrieval, web/tests/delegation.mjs --story with KATHA_LIVE_CHECK=yes completed a typed Hindi request, duration clarification, one-minute handoff, retrieval, verified writing and audio generation through a concluding sentence. The writer job and research events confirm this route. The test harness delegated and sources fields measure only separate question tools. Target 123 WPM. From the duration answer to first story PCM took 30.213 s, missing 15 s. Received 40.17 s of PCM for 60 s requested, 33% short. This measures generated audio only. No acoustic playback, microphone, or transcript fidelity test was performed in this run.

### Real-time 20-minute call on 2026-12-26

The live20.mjs run on commit 449848e lasted 1,201 seconds after connection. Gemini 4 Live and the selected NVIDIA Nemotron 3.5 Super VL were live. The headless Chromium input was silent and the output device was muted. Requests were typed through the keyboard sheet. No physical microphone or speaker was tested.

- Connection passed with one ready event and zero socket closures before hang-up. The client sent 59,705 virtual input frames. Most of the session was silent.
- The Hindi Shiva Purana story request produced the first conversational PCM about 1.0 second after submission. Web research collected four sources. The plan contained seven events. The first draft failed verification around 29 seconds after connection. No sections were saved. Story PCM and rendered narration were both zero.
- At five minutes of wall time the test asked the Brahma and Vishnu question. NVIDIA delegation occurred. Rendered conversation rose from 11.06 s to 42.02 s in total. No answer transcript was inspected. With no story playing this did not test overlap. Resume, ending coverage, drift, narration gaps and duration accuracy could not be measured. The original diagnostic script returned zero on time completion. The story test failed. The updated script sets a failing exit code for missed story checks.

Separate read-only opening tests reused the failed test plan. Two attempts encountered invalid structured output. With JSON object mode, the selected writer returned an accepted opening of 75 words against a 118-word goal. Sentence-count guidance was added afterward. No further paid call was made. The selected-model opening result does not establish full story delivery. To repeat only this developer check before cleanup, supply the failed test job ID in KATHA_TEST_JOB and KATHA_LIVE_CHECK=yes, then run cargo test --locked --bin katha verify_failed_opening -- --ignored --nocapture. The live script removes its own sample at hang-up.

After changes, cargo fmt --check, cargo test --locked (17 passed, 3 opt-in checks ignored), cargo clippy --all-targets --locked -- -D warnings, node --check tests/live20.mjs, npm.cmd test (8 passed), npm.cmd run lint and npm.cmd run build passed. The accelerated 20-minute audio fixture is separate from the real call.
The release build (cargo build --release --locked) and npm.cmd run e2e (five Playwright tests) passed. The restarted local service returned HTTP 200.

### Fifteen-minute real-time narration and spoken interruption

The ordinary spoken story request created a 15-minute job but writing stopped after one passage with a coverage error. The original playback path stalled at boundaries. A separate audio test used 15 prepared Hindi fiction passages totaling 3,056 words, authored by the selected NVIDIA model with the opt-in test helper. This fixture bypassed the normal outline and section verification process. Audio was generated live with Gemini 4 Live through the Katha Rust WebSocket session. No prerecorded narration was supplied.

The first prepared run lost the local server early. After restart, three sections rendered with repeated continuation requests before stalling. The final run used multiple responses on the same nonblocking Gemini tool call. It began from the first passage with the test audio cache cleared. It used one connection and no extra continuation requests at boundaries.

| Metric | Observed |
|---|---|
| Call | 961 s, no disconnects before hang-up |
| Received story PCM | 918.89 s |
| Browser AudioWorklet rendered story | 917.65 s including repeated material, +1.96% vs 900 s |
| Conversation rendered | 7.25 s |
| First story PCM / first worklet report | 6.274 / 6.367 s from connection |
| First local cut | 172 ms from approximate injected speech onset, excludes physical output latency |
| Second cut | 2,883 ms from the same onset, during a premature response |
| Interruption | 429 s of story, passage 8, saved cursor 294,800 samples at 24 kHz |
| Resume | 5.815 s after resume speech began, repeated 12.28 s from passage start |
| Transcripts | 14 of 15 passed the matcher. Passage 12 failed. Ending passed and rendered through sample 1,200,960 of 1,200,960 |
| Boundary proxy | About 0.6 to 1.2 s between server completion and next worklet progress. This exceeds 150 ms and is not an acoustic silence measurement |
| Worklet counters | No reported underruns or overruns |

The test failed its strict acceptance criteria. The reply included a lake reference. Full answer accuracy and exact wording were not established. The harness originally overwrote the first cut with the second in its summary. Timestamped events recorded both. The updated check retains the first cut and fails on extra cuts or resume drift above 500 ms. Physical microphone, speaker, Bluetooth and iPhone behavior remain untested. The browser device output was muted. Microsoft David supplied only English test listener speech through a virtual microphone. No physical microphone was opened. The temporary prepared job was deleted and the server reported the call ended.

To reproduce on Windows with PowerShell 7 and Microsoft David Desktop, start the release server on loopback with the saved models, Quick Start and a limit of at least 15 minutes. Use an idle server and allow quota for 15 text requests and a long voice session. From the project root run the following. An aborted prepared test can leave its labeled sample in History for retry or deletion.

```powershell
$env:KATHA_LIVE_CHECK='yes'
try {
    cargo test --locked --bin katha prepare_narration_test -- --ignored --nocapture
    if ($LASTEXITCODE) { throw 'Preparation failed' }
    Push-Location web
    try { node tests/live15.mjs --prepared } finally { Pop-Location }
} finally { Remove-Item Env:KATHA_LIVE_CHECK }
```

For an independent on-demand writing check, use node tests/live15.mjs without --prepared from web with the same opt-in. Offline verification passed cargo fmt --check, cargo clippy --all-targets --locked -- -D warnings, cargo test --locked (17 passed, four opt-in checks ignored), cargo build --release --locked and node --check tests/live15.mjs.

### Duplex and writing review · 2026-12-26

These results refer to different builds during the review. No final all-green paid test is claimed.

The most complete on-demand test used Gemini 4 Live, the saved NVIDIA Nemotron 3.5 Super VL selection, an original Hindi story and English test speech via a virtual microphone. The speaker device was muted. It started with a new spoken request, wrote all 15 passages, continued automatically and reached the ending with no extra recovery prompts or reconnects. The overall test failed on duration, gaps and one near-empty reading.

| Check | Measurement |
|---|---|
| First generated / first rendered story audio from connection | 27.105 / 28.567 s |
| Call length / rendered narration | 709 s / 644.07 s of 900 s requested |
| Mid-story interruption | One local cut, 172 ms after estimated speech onset |
| Question end / first rendered response | 335.719 s / 336.383 s, about 664 ms after the question |
| Reply | 4.78 s rendered. Caption checks detected Meera and lake. Semantics were not independently scored. |
| Cursor immediately before interruption / first resume sample | Passage 8 at 294,719 / 299,150 samples, absolute difference about 185 ms at 24 kHz. The cursor was sampled before speaking. This is not a word-level accuracy guarantee. |
| Transcript result | 14/15 matched including the resumed passage and ending. Passage 12 generated 0.9 s for 81 words. |
| Largest measured worklet gap | 2,053 ms before the subsequent buffer fix |
| Rendered ending | Final passage 1,208,402 of 1,208,402 samples |

Earlier checks exposed an unintended harness prompt during initial buffering and a disconnect. The harness now checks the last received story packet before requesting recovery. The server was restarted without an open terminal. These results do not validate physical echo, Bluetooth, Safari or Gemini Live 1 with live quota.

Later changes addressed the extra buffer delay, paused after a repeated near-empty reading, limited writing lead during active playback, and adjusted the word budget. A following run matched four consecutive passages without a reported boundary gap above 150 ms, then the writer omitted continuity metadata. Rust now constructs that record from the outline and saved assignments. After this change, a new run matched one passage before the next NVIDIA response reached its token limit. The final build retries a truncated story response once with concise instructions. No further paid runs were made. Full duration, consistent transcription, boundary timing, startup latency and successful recovery from real provider truncation remain open acceptance items.

Offline verification included cargo fmt --check, cargo clippy --all-targets --locked -- -D warnings, cargo test --locked (25 passed, four opt-in tests excluded), cargo build --release --locked, npm.cmd run lint, npm.cmd run build and npm.cmd test (12 passed). Regression fixtures cover a 12.28 s interrupted prefix across restart, voice isolation, a truncated ending, an 81-word near-empty turn, repeated provider handoffs, a question with a mid-sentence pause, late microphone frames, continuity recovery and retry limits. Simulated overlap and recovery scripts exercise both model configurations. The database reports migration 5 successful.

Final browser checks passed with npm.cmd run e2e (six Playwright scenarios), node tests/overlap.mjs and node tests/recovery.mjs. The restarted service returned HTTP 200 on loopback.
