# Test report · 2026-12-26

Local Windows host, stable Rust 1.101.0 for x86_64-pc-windows-gnu, Node 24, SQLite WAL, Playwright Chromium headless. No API credentials, paid traffic, physical microphone/speaker loop, iPhone or tailnet proxy change. Original reference files preserved.

## Reproduction

Stop the release executable before rebuilding it on Windows. The browser suite uses a temporary data directory and requests an available port with `KATHA_PORT=0`.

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

## 2026-12-26 live Hindi narration at d6f717b

**Single-call acceptance failed.** The story reached its ending across two real provider calls. Gemini 4 Live and NVIDIA nvidia/nemotron-3.5-super-vl-120b-a12b ran in Quick Start. Headless Chromium used Microsoft David English voice fixtures through a virtual microphone and muted device output. Timing reflects browser AudioWorklet rendering. Physical echo, speaker latency, human comprehension, answer correctness and Bluetooth were untested.

From web in PowerShell run `$env:KATHA_LIVE_CHECK='yes'` then `node tests/live15.mjs` with configured credentials. This consumes provider quota. The original fiction prompt requested 15 minutes in Hindi about Meera finding a hidden lake.

- First call exited 1 with Narration stalled. First story PCM arrived 27.94 s after prompt onset and rendering began at 29.59 s. No separate acknowledgement was observed. The gap after passage 2 was 20.869 s and required a spoken reminder. Passage 3 failed transcript comparison. The cause of the mismatch is unknown.
- At about 7 min 12 s of narration the question about Meera triggered one local cut signal after 188 ms. First conversation PCM arrived 9.09 s after injection, later than the 8.64 s question fixture measured separately. The spoken resume request and two retries produced no further tracked story playback. All 15 scripts completed.
- For recovery only, a temporary copy preserved the test scripts, sample counts and interrupted prefix with its saved cursor before harness cleanup. An in-memory variant of prepared mode selected that copy, spoke the resume prompt, disabled the second interruption and checked passages 8 through 15. This separate test exited 0. Playback began at sample 301657 of passage 8 at 24 kHz, matching the saved position. Regenerated word alignment remains approximate. All eight passages verified, with 479.811 s rendered, a 45 ms maximum measured gap, zero reported underruns or overruns and no reminders. Final position matched 1056960 of 1056960 samples.
- Combined story length was 912.20 s (1.36% over target), consistent with the rounded first playback counter plus recovery. 14 of 15 passages verified. The second call does not establish same-call resume. The temporary copy was removed, the call ended and loopback returned HTTP 200.

## Live recovery and writer follow-up

Used the configured Gemini 4 Live and NVIDIA Nemotron 3.5 Super VL. Both calls used real-time headless Chromium, a synthetic English listener and Hindi narration. Device output was muted. All positions below are worklet measurements, with the last pre-question server-bound cursor used for the resume comparison. They do not prove acoustic playback.

- From web, set `$env:KATHA_LIVE_CHECK='yes'` and run `node tests/live15.mjs`. This paid run exited 1. First story render was 28.906 s from request onset. Seven consecutive passages verified and no gap above 150 ms was reported. At about 351 s of narration, a local cut took 182 ms. The next draft failed the missing-or-repeated check after eight passages had been written. The harness ended while the question was pending. No resume or ending result. Subsequently changed the opening length threshold for longer fiction, removed exact duplicate fiction paragraphs before review and added bounded corrective drafting. No completed 15-minute retest of these changes.
- From web with the same opt-in, `node tests/live15.mjs --short` exited 0. A four-minute request yielded 221.956 s of narration (7.52 percent short) in one call. First conversation PCM arrived 5.812 s after request onset and first story render 17.107 s after onset, above the 15 s onset target. Acceptance-to-ack timing was not captured precisely. One cut at 175 ms. Question ended at 68.813 s, first response at 69.427 s. Caption checks found Meera and lake. Semantic accuracy and NVIDIA delegation of this particular reply were not established. Spoken resume at 77.180 s returned to passage two at 82.547 s. Sample difference (298633 minus 291232) / 24000 was 308 ms, including cursor reporting lag and speech before the cut. No extra prompt, disconnect, overrun or underrun. Maximum measured render gap 45 ms. Four of four transcript checks passed and final offset matched 1526400 samples. An echo event occurred without physical speaker feedback. Added stable-delay confirmation for ambiguous matches afterward. The final echo change was tested with fixtures only.

Local checks included cargo fmt --check, cargo clippy --locked --all-targets -- -D warnings, cargo test --locked (30 passed and four opt-in tests skipped), npm.cmd run lint, npm.cmd test (12 passed), npm.cmd run build and cargo build --release --locked. Vite reported ignored lucide-react use-client directives. The first npm.cmd run e2e attempt conflicted with the running app on port 9147. With the app stopped, all six passed. The browser scripts node tests/overlap.mjs and node tests/recovery.mjs used simulated providers for both model configurations. The real runs did not cover Gemini Live 1, physical speakers, Bluetooth, Safari, scripture research or 30–120 minute durations.

## Quick Start latency follow-up

From web with the local release running, set `$env:KATHA_LIVE_CHECK='yes'` and run `node tests/live15.mjs --startup` (uses provider quota). The fixture requests four minutes of original Hindi fiction in English and stops one second into passage two. Real Gemini 4 Live and NVIDIA Nemotron 3.5 Super VL, virtual microphone, muted Chromium. Speech boundaries use a waveform threshold. Playback uses the first positive AudioWorklet progress report and excludes call connection time. No physical output measurement.

Final build passed one focused run. First render took 10.419 s from speech onset and 6.561 s from end of speech. The latter included 1.329 s to handoff, 3.475 s through script dispatch, 0.590 s until story PCM and 1.167 s to the first render report. First conversational PCM arrived 0.485 s after acceptance. Opening transcript verified, second passage automatic, 45 ms maximum gap, no underrun or overrun.

Intermediate builds had real failures. The full --short run had a 15.685 s startup and 458 ms gap. Focused runs saw 22.331 s and 16.283 s startups, a 10.407 s startup with a 4.517 s transition gap, an incomplete outline and a 26.015 s startup after rejecting a 33-word opening. Fixes included immediate worker notification, direct Windows DPAPI, compact planning with one malformed-outline retry, accepting complete short scenes independently of WPM, correcting the next passage budget and buffering after acknowledgement. The final result is one observation, not a percentile. Long-story duration, researched stories, physical audio and other model combinations were not retested on the final build.

Checks passed with cargo fmt, cargo test --locked (31 passed, four opt-in tests skipped), cargo clippy --all-targets --locked -- -D warnings, cargo build --release --locked, npm.cmd run lint, npm.cmd run build and npm.cmd test (13 passed).

## 2026-12-27 real web retrieval and scripture tests

- cargo test --locked passed 39 offline checks, with four opt-in checks excluded. cargo clippy --locked --all-targets -- -D warnings, npm.cmd run lint and npm.cmd run build passed.
- cargo test --locked --test research public_web -- --ignored --nocapture passed for Chandrayaan-3, a Shiva Purana index and Lingodbhava. The final 17.70 s run checked non-Wikipedia publishers and required a page mentioning Brahma, Vishnu and the pillar together. Google responded without usable HTML results. DuckDuckGo also supplied zero candidates. Bing returned eight candidates and Yahoo Japan ten per query, before filtering. Counts are not evidence quality. Related pages were read on the scripture index. The opt-in Google Programmable Search connection was not configured or verified.
- In web with the running local app and $env:KATHA_LIVE_CHECK='yes', node tests/delegation.mjs --scripture and node tests/delegation.mjs --scripture --story used typed Hindi requests through a real Gemini 4 Live session with NVIDIA Nemotron 3.5 Super VL. An initial list grouped events by scripture division. An initial story failed editorial review for repetition. After revising both, the list returned three individually indexed events and five research links in the sources sheet, with 11.91 seconds of provider audio beginning after 22.798 seconds. The separate test asked for duration, retrieved evidence, completed the writing job and generated 40.28 seconds of Hindi narration for a one-minute request. First story audio took 45.788 seconds. Output transcription matched the draft. Story research was checked through writer events, separate from the list discovery panel. Both timing targets missed. These tests measure generated audio only, without microphone or speaker playback. They do not independently validate every claim against a critical edition.
- After these provider checks the deep link relevance threshold and duplicate URL ranking changed. The offline suite and live public-web test were rerun on that revision. No further paid provider calls were made.

## 2026-12-27 reader regression

- cargo test --locked passed 36 binary and eight integration tests. These included search-frame parsing, private destination and form restrictions, and a generated PDF round trip with invalid document rejection. The first overlapping integration build hit a locked test executable on Windows. Sequential reruns passed. cargo clippy --all-targets --locked -- -D warnings passed.
- cargo test --locked --test research -- --ignored --nocapture --test-threads=1 passed both checks in 46.04 seconds. One test ran the installed browser on a controlled JavaScript-generated paragraph and chapter link. The other searched three real public queries. Exa returned five candidates per query. Bing and Yahoo Japan returned candidates, while Google HTML and DuckDuckGo yielded none. The result sets included the Indian government Chandrayaan PDF, Shiva Purana indexes and a linked account of Brahma and Vishnu. An earlier live run also extracted rendered ISRO content. Results and ordering can change. No CAPTCHA interaction was attempted.
- Final regression passed cargo fmt --check, cargo clippy --all-targets --locked -- -D warnings, cargo test --locked (38 binary and 8 integration tests), cargo build --release --locked, npm.cmd run e2e in web (6 passed), git diff --check and HTTP GET / (200).
- From web with $env:KATHA_LIVE_CHECK='yes', ran node tests/delegation.mjs --scripture and node tests/delegation.mjs --scripture --story using Gemini 4 Live and nvidia/nemotron-3.5-super-vl-120b-a12b. These were real provider calls via typed Hindi requests, measuring received PCM until turn end. No physical microphone, speaker or long-duration test. Timings include research, generation and network. The story clock starts after answering the duration question.
- The first list returned two entries while announcing three. The revised extractor returned three entries twice. The first retry included two moments from one tale. After specifying independent arcs the last list returned three source-linked entries from five candidates, first PCM at 21.05 seconds. The harness checks source indices and counts, not factual correctness or narrative independence.
- The first two story requests were rejected for coverage. After adding separate prose passages for assigned events the one-minute story passed transcript verification but generated only 18.22 seconds with first PCM at 23.46 seconds. Added sentence targets and optional pacing edits in the same review pass.
- Final one-minute story retest completed with transcript verification, 47.80 seconds of generated narration and first PCM at 25.14 seconds. Both the 15-second start target and the 10 percent duration tolerance were missed. Transcript matching does not establish source accuracy or actual listening.

## 2026-12-27 model-directed research regression

- cargo fmt --check, cargo clippy --all-targets --locked -- -D warnings, cargo test --locked (39 binary and 8 integration passed, 6 ignored), cargo build --release --locked, npm.cmd run e2e from web (6 passed), git diff --check and local GET / (200). The initial compile found two test references to the removed selector. Updated them to test the readable-page rule. Agent fixtures exercise following links, duplicate searches and IDs, blocked evidence, unsupported tool calls and budgets.
- cargo test --locked --test research -- --ignored --nocapture --test-threads=1 passed 2 in 41.58 seconds. The network test explicitly exercises both discovery tools and opens a sample of candidates. Read a rendered ISRO page, a government PDF, and Shiva Purana chapters. Google HTML and DuckDuckGo yielded no candidates here. The second test uses a controlled JavaScript fixture in Chromium.
- From web with $env:KATHA_LIVE_CHECK='yes', node tests/delegation.mjs --scripture returned 3 entries from 2 selected sources. First answer PCM arrived at 6.262 seconds. With --scripture --story the duration question was asked and a one-minute Hindi Lingodbhava story returned 54.16 seconds of generated PCM. Transcript verification passed. First story PCM came 18.773 seconds after the duration reply, missing the 15-second target. The generated duration was 9.73 percent short. Story research runs in the job worker, so the harness's delegated and discovery counters only apply to the separate list test.
- Both real tests used gemini-4-live and nvidia/nemotron-3.5-super-vl-120b-a12b. Action events showed semantic search, open sources and sources selected, about 3 seconds for the list and 7 seconds for the story based on whole-second timestamps. Neither required follow-up navigation or switching search tools. These are typed WebSocket requests and generated audio measurements. They do not prove factual correctness, physical playback, duplex performance or long-session stability.

## 2026-12-27 story workflow acceptance

The prompt in Downloads and the copy in this repository matched byte for byte. SQLx applied migration 0006 to the service database and isolated test databases. The service database reported success at version 6. The configured Gemini 4 Live and nvidia/nemotron-3.5-super-vl-120b-a12b preferences were preserved.

### Live provider results during development

The live browser checks used the installed service on localhost, a silent input stream, typed requests, muted Chromium output and the real AudioWorklet. Ack is the estimated first conversation render relative to accepted job arrival. First story is the first worklet progress observation relative to sending the request. Durations sum rendered sample increments. They exclude conversation and buffering. Gaps are differences between render reports after allowing for sample duration. The timing of changes at physical speakers is unknown.

- First live20 run stopped before playback. Acknowledgement took about 483 ms. The draft returned invalid evidence references. Changed the long factual workflow to separate writing from editorial passage selection.
- Second run rendered 302.03 seconds. Ack 567 ms, first render 52.010 s, maximum observed gap 304 ms. The typed Hindi interruption at five minutes received conversation audio. The Hinglish resume returned to section 7 at offset 546088, compared to 544104 before the question, a difference of 82.7 ms. The run did not establish answer correctness or delegation. Five sections matched the transcript and one did not. The writer stopped on section 9 because the evidence could not support the draft. The selected Hindi source covered the dispute, pillar and search for the limits but lacked clear support for worship.
- Added independent coverage review with passage IDs. An early version that asked the editor to copy verbatim excerpts exhausted its decision limit. The revised opt-in evidence_live check passed after following links and selecting three related pages from one publisher. A keyword check found all four themes. This is not scholarly verification.
- Third live20 run with the coverage check found markers of all four themes. Ack 612 ms, first render 32.200 s, max gap 45 ms. It stopped at 297.21 seconds before the interruption when the writer rejected section 8 as invalid or repetitive. Three sections matched their transcripts and two did not. Subsequently added pre-review formatting cleanup, exact paragraph deduplication, handling for unchanged editorial responses and re-verification of cleaned revisions. Transcript comparisons also handle joined and split words when the complete character sequence matches.
- The one-minute live20 --fiction case returned 61.80 s of rendered narration, one verified ending, no public research events in the service database, and no evidence entries. Ack 630 ms, first render 14.991 s, maximum observed gap 45 ms.
- live_default_smoke returned 84,961 generated samples from Gemini Live 1. This was an isolated real voice response, not a second 20-minute story. No model preference was changed.

- Fourth live20 attempt acknowledged at about 447 ms but failed evidence coverage before narration after about 26 seconds. No live attempt verified the full 20 minutes or single ending.
- Final change extends the independent NVIDIA review to all unique pages actually read, keeping the original shortlist first and retaining supporting pages when reducing the result to five. An offline regression test covers a resolution outside the shortlist. A fresh evidence_live check passed in 6.40 seconds with three pages and keyword matches for dispute, pillar, limits and worship. This check did not run the writer or voice pipeline. The full live test was not repeated after that change.

### Independent tests

The in-process Rust fixture uses 20 sections of 1,440,000 samples, records simulated playback at five minutes, asks a Hindi question about Brahma and Vishnu and resumes with a Hinglish request. It checks for no replay of the completed section, no ending in the question context, one ending and a total of 28,800,000 reported samples. A separate JavaScript fixture executes the actual worklet under accelerated time with a side conversation. Neither uses real speech recognition. Tests include measured seeking, interruption and repair across a restart, missing evidence, disabled URLs, orphan tool cancellation, empty queues and generation rejection.

### Reproduction

Run in PowerShell from the repository. Stop the local service before building the release executable and running Playwright, which starts a temporary service on the same port.

```powershell
Set-Location D:\Story_App
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo test --locked --test research -- --ignored --nocapture --test-threads=1
Push-Location web
npm.cmd run lint
npm.cmd test
npm.cmd run build
Pop-Location
cargo build --release --locked
Push-Location web
npm.cmd run e2e
Pop-Location
.\Start.ps1
```

In a separate shell with the service idle, run the browser recovery fixture. The remaining commands spend real provider quota. Run only within the desired budget.

```powershell
Set-Location D:\Story_App
node web/tests/recovery.mjs
$env:KATHA_LIVE_CHECK='yes'
try {
  cargo test --locked live_default_smoke -- --ignored --nocapture
  cargo test --locked evidence_live -- --ignored --nocapture
  node web/tests/live20.mjs --fiction
  node web/tests/live20.mjs
} finally { Remove-Item Env:KATHA_LIVE_CHECK }
```

### Final build checks
- cargo fmt --check, cargo clippy --all-targets --locked -- -D warnings and cargo test --locked passed. The Rust suite ran 50 binary and eight integration tests. Opt-in checks are reported separately. The Vite production build, frontend ESLint and 13 JavaScript tests passed. cargo build --release --locked passed. All six Playwright tests passed, including the attachment consent path. node web/tests/recovery.mjs passed both model configurations with a simulated WebSocket and device change.

## Playback, repeated replies and pause recovery

Ran cargo fmt --check, cargo clippy --all-targets --locked -- -D warnings, cargo test --locked (57 binary tests and eight integration tests passed, eight opt-in checks skipped), npm.cmd run lint, npm.cmd test (14 passed), npm.cmd run build, cargo build --release --locked, npm.cmd run e2e (six passed) and node web/tests/recovery.mjs (both model configurations passed with simulated sockets). Localhost returned HTTP 200.

The Rust duplex fixture now injects different IDs for the same question and a duplicate spoken turn. It asserts one output. A separate test checks two pauses inside a buffered section with nine seconds of generated lead, exact PCM offsets, and rejection of stale generation reports. The simulated 20-minute test still passes. The targeted evidence repair has fixture coverage for preserving prior citations. No real long-form or physical speaker test was run for this revision.

For the opt-in live pause test, use the live-test environment variable above and run node web/tests/live20.mjs --pause with the service idle. The two runs used Gemini Live 1 and the selected NVIDIA writer, real-time muted Chromium playback, a silent microphone and typed Hindi pause and Hinglish resume. Both requested one minute of Hindi fiction. Both reached the transcript-matched ending once, with no manual recovery or web sources. Both failed overall timing acceptance.

| Run | First story render | Resume cursor difference | Max narration gap | Rendered story | Ack |
| --- | --- | --- | --- | --- | --- |
| Initial | 14.713 s | 230 samples (9.6 ms) | 299 ms | 51.50 s | 583 ms |
| Increased continuation lead | 10.159 s | 417 samples (17.4 ms) | 45 ms | 34.89 s | Invalid measurement |

Each run logged one underrun. In the second run it occurred before the story. Pre-acceptance audio made the second acknowledgement estimate negative. The harness now rejects missing acknowledgement data and ignores render intervals starting before acceptance. After these runs the Rust writer gained a bounded length correction for one-minute fiction, and the acknowledgement guard was tightened. These final edits passed offline checks and have not had another paid provider run. Cursor differences compare browser observations, with no physical acoustic measurement.

## Ten-minute Hindi narration with a planned midpoint question

**Failed at section four.** Ran the installed Quick Start release with Gemini Live 1 and nvidia/nemotron-3.5-super-vl-120b-a12b. Used a new fictional Hindi story, Chromium, virtual silent input and muted real-time AudioWorklet output. Input was typed. This test measures rendered samples and browser timing, without physical microphone or speaker measurements.

- First story render came 15.566 seconds after the request. Conversation audio began before the job handoff, so acknowledgement timing is inconclusive.
- After two verified sections (70.56 seconds), there was no new audio even after the automatic retry. Four written sections were available. The harness sent one extra resume prompt at 153.3 seconds of wall time. Section three began at 155.7 seconds. The wall-clock gap was about 67 seconds. The worklet clock recorded 59.6 seconds.
- Section three matched its script. Section four produced two incomplete turns. The app paused. SQLite showed all ten written, three verified, no saved audio or prefix for section four, and a cursor of 168892 samples behind the earlier high-water position of 257281 samples within that section. This does not establish which words repeated.
- The harness timed out after 100 seconds without further story playback. About 334 seconds elapsed. Browser output attributed 148.30 seconds to narration including incomplete attempts. The three verified sections total 130.50 seconds. The five-minute question, Hinglish resume after that question, and ending were never reached. The run exited 1. The harness was then changed to print a final summary on stall as well.

Reproduce only with available provider quota and Katha idle in Quick Start mode.

```powershell
Set-Location D:\Story_App
$env:KATHA_LIVE_CHECK='yes'
try { node web/tests/live20.mjs --ten } finally { Remove-Item Env:KATHA_LIVE_CHECK }
```

## Delivery regression checks and provider runs

Used the same command as the ten-minute test above, with the same configured providers and muted real-time Chromium output. The following are successive builds. No ten-minute run passed all criteria.

- First revision recovered the silent section-three transition automatically, with a 4.237 s maximum measured gap. Section three then deviated from the script after about 33 words. The test stopped at 137.58 seconds of rendered narration. This led to checking alignment throughout a passage and persisting its remaining script.
- Second revision reached all ten sections, with 564.69 seconds of rendered story audio. First render 8.621 s, acknowledgement 682 ms. A typed Hindi question at 300.48 s produced one conversational generation with the expected keyword. It was not delegated. The Hinglish resume was in the same section, 659 samples (27.46 ms) from the prior reported cursor. The browser logged ten underruns and a longest completed gap of 46.821 s. Three reconnections occurred. Eight sections matched, the ninth was unverified, and the final section paused with 524 characters of saved text remaining. The stall timeout fired after another 100 seconds without progress. No ending was verified.
- Added direct in-story question routing, early rejection of unrelated openings, a new recovery tool request and shorter first silent timeout. The separate one-minute test used node web/tests/live20.mjs --question with KATHA_LIVE_CHECK=yes. It confirmed NVIDIA delegation and an answer keyword, with two audio generations, 27.5 ms resume difference, one verified ending, 45 ms maximum gap and zero underruns. It missed first audio (21.481 s) and duration (50.56 s). The subsequent change discards late outgoing narration until the interrupted provider turn ends. The harness now requires one answer generation.
- Repeated --question on the revised interruption boundary. The provider acknowledged at 629 ms and narration began at 11.973 s. NVIDIA delegation was observed. Exactly one answer generation contained the expected keyword. The same section resumed 1853 samples (77.2 ms) from the last observed position. One transcript-matched ending played with no underruns and a 45 ms maximum gap. The 60-second request rendered 39.57 seconds, so the harness exited 1. The later short-fiction pacing change requests only a missing middle from the editor when practical. It passed the local preservation test and has not been remeasured live.
- Final checks passed with cargo fmt --check, cargo clippy --all-targets --locked -- -D warnings, cargo test --locked (65 binary and eight integration tests passed, eight opt-in checks ignored), cargo build --release --locked, node --check web/tests/live20.mjs, npm.cmd run e2e (six passed), and node web/tests/recovery.mjs (both simulated voice configurations). These results do not establish a ten-minute live pass. The later recovery and answer changes have not had another long provider run.

## 2026-12-29 · Hindi fiction and Continuous playback

A saved 20-minute fiction draft passed NVIDIA review after removing a repeated sentence that differed by one emphatic word. The 3,284-word manuscript had 240 normalized sentences, zero exact duplicates and zero repeated 12-word spans. Those checks cannot rule out every semantic repetition.

The initial Gemini 4 Live recording stopped during preparation of section 11. An opening arrived in mixed Devanagari and Romanized Hindi. Retrying on an incomplete transcript interrupted the provider and consumed the remaining attempts. Continuous mode now checks completed turns before retrying a mismatch. A separate regression covers rejection of a divergent opening even if the last four words match.

In an isolated profile, the live Chromium check reused ten verified recordings after checking the concatenated text against the revised manuscript. Gemini 4 Live recorded the remaining ten sections. The first story audio arrived about 550 seconds after rejoining. All 20 sections played in order for 1,147.093 seconds (19:07.093), within 4.5% of the target. There was one ending, no manual continuation, no skipped or duplicate packets, no unsolicited audio and no buffer underrun or overrun. The largest measured delivery gap was 3 ms. The final saved position was sample 1,349,571 of 1,349,571 in section 20.

During that long debug run, tempo adjustment delayed microphone processing and triggered 81 input drop notices. A subsequent change lets playback poll the tempo worker while serving microphone and control messages. A separate Chromium replay on the updated debug build used the same first two recordings, reached sample 1,510,874 of 1,510,874 in 117.161 seconds and logged zero input drops. Maximum playback gap was 2 ms. A deterministic test holds the worker across a pause and checks that its stale audio cannot enter resumed playback. These browser runs used muted output and silent virtual input. They did not measure physical microphone recognition.

The final local checks passed with 149 Rust tests, 11 opt-in tests skipped, 20 audio tests and 10 Playwright tests. Formatting, Clippy with warnings denied, frontend lint, web build and Windows release build passed.

## 2026-12-30 · Evidence recovery and Continuous playback

The most recent failure in the normal profile occurred during writing. A four-minute request stopped at 579 words against a goal of 676. A previous 20-minute true story had one 637-word source and failed a repetition check. Neither failure reached Gemini recording. The checks below used separate SQLite profiles, copied jobs where indicated and real provider traffic. The browser ran Chromium with muted output and a virtual input device.

| Live browser case | Preparation | Rendered story | Observations |
|---|---|---|---|
| History, retry of the four-minute failed request | The NVIDIA writer approved 669 Hindi words. Gemini Live 1 recorded four sections. First story audio at 285.709 s. | 240.000 s | Four verified sections in order, one drain and one ending. Maximum measured gap 2 ms. Last sample 1,440,727 of 1,440,727 in section 4. |
| History, unplayed 20-minute researched biography | Started with an approved 3,103-word manuscript and zero recordings. Gemini Live 1 recorded and verified all 20 sections. First story audio at 1,253.650 s. | 1,200.000 s | One automatic voice reconnection during preparation. Sections 1–20 played once in order with a maximum gap of 2 ms. Last sample 1,424,773 of 1,424,773 in section 20. |
| New one-minute Hindi fiction with spoken pause and resume | First acknowledgement at 668 ms. First story audio at 70.190 s. | 60.100 s including a small replay on resume | Microsoft Ravi speech supplied through the virtual microphone to Gemini Live 1. The stop followed the end of the recorded command by 545 ms. Pause and resume reported sample 364,339. Playback reached sample 1,440,000 once. |

The two uninterrupted cases had zero reported packet discontinuities, unsolicited replies, unintended pauses, underruns or overruns. A separate check of the scripts found zero duplicate normalized sentences or repeated 12-word spans among 47 and 194 sentences respectively. This check cannot detect every paraphrase. The 20-minute playback used a saved manuscript. Preparation time is additional to listening time. These runs did not test a physical microphone, loudspeakers or iPhone Safari.

Subsequent fresh trials exposed more failures. One Gemini Live 1 call was rate limited at setup. A Gemini 4 Live request retrieved a short account surrounded by other stories. Two earlier writer builds stopped before recording with 587 and 414 words against 696 requested. Search, source extraction and draft recovery were revised after these trials. All tests used the chosen model for each run. The saved voice preference in the normal profile was unchanged.

## Gemini 4 Live follow-up on December 30

After the saved four-minute request reached 625 reviewed words, a Gemini Live 1 setup attempt hit a provider limit. A separate test profile used Gemini 4 Live with the approved script and no prior recordings. All four sections verified before playback. First story audio arrived after 216.243 seconds of voice preparation. Chromium played 224.598 seconds in sequence with a 2 ms maximum measured gap and drained once at sample 1,342,443 of 1,342,443 in the last section. There were no unintended pauses, underruns, overruns, unsolicited replies or discontinuities. The 38 sentences contained no normalized duplicates or repeated 12-word spans. The recording was 6.4% short of the four-minute request, within the ten percent live test tolerance.

The writer tests include a one-word correction at the duration threshold, an unsupported century in a spoken Hindi date, and a missing or unrelated passage ID during expansion. A separate 20-minute draft exposed a mismatch between the requested citation and the example JSON schema. The writer returned the reference as prose or left it blank. The format was corrected and the same two sample batches then produced usable citations.

### Chapter extraction and continuity checks

A fresh four-minute request exposed two distinct research problems. One result omitted the beginning of two paragraphs inside the chapter while retaining a synopsis and a list of later questions. On another search a long supplemental article hid the fact that the four verified references spanned only 271 words on the primary page. Both runs stopped before recording.

The revised extractor retrieved 866 words on the first publisher's page, preserved both transitions, and excluded the preview and FAQ. The opt-in test `public_web_chapter` checks that live page. A generated local fixture covers the same layout, a short FAQ page, and a long uninterrupted chapter. Multiple pages now contribute to the episode length check according to their verified roles.

A further browser run retrieved that chapter and the preceding one. The writer tried to pack 514 words of opening notes into about 348 spoken words. An isolated replay produced one 561-word paragraph. After changing the scene instructions and fitting optional detail inside the two endpoints, the same saved outline produced 729 words. Editing then exposed a reviewer that conflated the appearance of an object with a character emerging from it later.

A live review comparison used the same 635-word draft, a copy with the resolution removed, and one with the opening repeated. The revised NVIDIA review accepted the intact account and rejected the missing resolution. The model alone missed the deliberately copied opening. The application also runs independent text checks and requires ordered quotes from the spoken script. Tests cover copied openings, missing endings, invented quotes and out-of-order references.

The browser retried the unpublished, previously reviewed script from History. It used the same four-minute request, 635 words and zero saved recordings. Gemini 4 Live rejected and replaced one unrelated take before playback. The first audio played at 230.250 seconds. The browser rendered 217.008 seconds, 9.6% short of the request. Four verified sections played once, with a maximum gap of 2 ms, no underruns, overruns, discontinuities, unintended pauses, prompts to continue or unsolicited audio. The last position was 711,745 of 711,745 samples in section four. The script had 36 sentences with no normalized duplicates or repeated 12-word spans.

### Open-ended biography

On a new browser request for a twenty-minute inspirational biography, Gemini chose the history category. The original search combined the narration style with the subject and found unrelated biographies of storytellers. The job stopped before writing. The factual research workflow now handles both accepted categories, excludes the saved display style and drops exhausted search state on failure.

## 2027-01-01 · History recovery and live playback

These checks used isolated profiles and the configured NVIDIA writer. Live browser runs used Chromium, a virtual microphone and muted output. Elapsed preparation time is separate from the duration of the audio rendered by the browser.

A four-minute Hindi retelling had restarted after reaching the ending. Two translations of the same episode had been supplied as successive passages. A later edit also repeated a closing action within the same sentence. Early runs stopped in manuscript review before recording. The writer now preserves source boundaries, resets editing state on a new outline and checks for a repeated clause after a correction.

A browser retry from an unpublished copy of that draft passed NVIDIA review with 624 words, 27 sentences, no repeated normalized sentences and no repeated 12-word spans. Gemini Live 1 recorded four sections from scratch. All four were verified before playback. The raw audio measured 220.45 seconds. Playback began after about 244 seconds and rendered 240.000 seconds with a 2 ms maximum measured gap. There was one ending and one drain, zero underruns, overruns, unsolicited audio or packet discontinuities, and no intervening prompt. The final saved sample was 1,295,967 of 1,295,967 in section four.

Another run started from the original failed History entry, retrieved an 832-word chapter and reached an editorial dispute. The reviewer treated an immediate reaction as evidence that the resolution was missing. After separating the source comparison from the continuity decision, live NVIDIA checks on the same material accepted the complete version, rejected a version with the final three sentences removed and rejected a copy with the opening repeated. This comparison tested the reviewer alone.

A separate run started from an approved, unplayed 3,103-word Hindi biography with no saved recordings. Gemini Live 1 generated and verified all 20 sections before playback. The first story audio arrived after 1,133.067 seconds. Chromium played 1,189.190 seconds (19 minutes 49 seconds) in order, with one ending and one drain. The maximum measured gap was 3 ms. The browser reported zero unintended pauses, discontinuities, unsolicited audio, underruns or overruns. History reached sample 1,377,289 of 1,377,289 in section 20. The server logged one microphone input drop notice during recording preparation and none during playback. The 194 normalized sentences contained no duplicate sentences or repeated 12-word spans. The test used a saved manuscript, so this result measures recording and playback only.

A fresh four-minute trial exposed a separate problem. An edit to a 651-word draft added an alternate version of the ending. The publisher rejected the draft before narration. The writer now plans verified episodes of three minutes or longer in sequence and rejects edits that introduce repetition into clean drafts. A regression test checks an alternate telling across a sentence boundary.

A new four-minute browser request reached playback after 442.927 seconds. The first source used 758 words including the synopsis and other page content. The short draft was set aside. The app found a longer account, approved 570 words and verified all four Gemini Live 1 recordings. Chromium reached the final sample without a pause, with one drain, one ending and a maximum gap of 2 ms. This run **failed duration**. The raw recording measured 188.290 seconds and the previous adjustment produced 207.119 seconds against a 240-second request.

The timing regression uses the four measured sample counts. It reproduced 207.119 seconds before the fix. It now checks the adjusted duration, all section start times and the same playback clock after resuming. A separate test checks pitch and the last sample. The manuscript length checks and the browser acceptance tolerance remain unchanged.

### Fresh requests after the timing and source changes

The next Chromium request started in an empty History with a four-minute Hindi story from the Shiva Purana. The app found a short source, checked the episode length and obtained a fuller chapter before starting the first draft. That follow-up took eight seconds. NVIDIA approved 661 words in 36 sentences, with no exact repeated normalized sentences or duplicate 12-word spans. The script was ready after about 77 seconds. Gemini Live 1 retried silent or mismatched readings during preparation. All four recordings verified before the first story packet.

- Spoken acknowledgement arrived after 450 ms. First narration started after 419.481 seconds. The raw recording measured 226.751 seconds. Chromium rendered 240.000 seconds in order with a 1 ms maximum measured gap. There were no unexpected pauses, extra replies, packet discontinuities, underruns or overruns. One ending, one drain, no manual continuation, final saved sample 1,487,819 of 1,487,819.
- A one-minute fiction run hit a writing cutoff at 163 words against 184 requested. A regression now exercises that exact length with a full continuity review in Continuous mode. Precise Duration and Quick Start retain their original checks.
- The next fresh one-minute bedtime story had 165 words. The raw recording measured 51.740 seconds and the prepared playback measured 60.000 seconds. Acknowledgement took 588 ms and first narration arrived after 64.177 seconds. The virtual microphone played prerecorded spoken English commands to Gemini Live 1. Playback stopped 469 ms after the recorded pause phrase ended. Pause and resume both reported sample 362,399. The browser rendered 60.098 seconds including the short overlap at interruption. It reached sample 1,440,000 of 1,440,000, drained once, and showed no buffer underrun or overrun. The maximum measured gap outside the requested interruption was 2 ms. This measures browser timing. It does not establish physical speaker latency or meet a 200 ms acoustic interruption target.

### Twenty-minute History retry and Hindi dates

A Chromium retry on an isolated copy of the failed inspirational story selected four sources (4,292 words) and wrote a 2,995-word Hindi biography. Source checks for all 20 passages finished before recording. The first attempt stopped during preparation of passage five. Its four verified recordings remained usable.

The next browser run reused those four and generated the remaining 16 with Gemini Live 1. Preparation on this retry took 1,164.821 seconds. The raw recording measured 1,160.66 seconds. The browser rendered exactly 1,200 seconds, all 20 passages in order, with one ending and one drain. The largest measured gap was 3 ms. No unsolicited replies, packet discontinuities, underruns, overruns or requests to continue occurred. The final cursor was 1,400,224 of 1,400,224 samples. The input path logged five microphone drop notices during playback. The test used a virtual microphone and muted Chromium.

This run preceded the number comparison fix. All eight rejected takes captured on the retry differed only in written versus spoken years. The new verifier accepted all eight in local replay. Negative tests change the year and require rejection. No captured transcript logging is enabled in the application.

The original draft passed literal duplicate checks but included paraphrases. A separate editing trial reduced the draft from 2,995 to 2,642 words and retained one telling of a previously duplicated election result. Supplementary research retrieved two detailed sources. A subsequent edit reached 2,699 words and failed the duration check. This shorter draft was never published or played. Long factual writing remains dependent on the available evidence and the provider's output.

### Spoken controls after the pause command change

A fresh Gemini Live 1 run played through a spoken pause. The local matcher did not cover the final word in “Please pause the story now.” The exact transcript from that run was unavailable. The matcher now accepts that phrasing and regression tests cover negative commands and questions.

A fresh one-minute story on Gemini 4 Live passed in muted Chromium with prerecorded commands through a virtual microphone. The provider acknowledged the request in 579 ms. Several rejected takes and a reconnect delayed first playback until 162.907 seconds. Recording recovered automatically and the browser received a verified section. Playback stopped 480 ms after the pause phrase ended and resumed at the same sample, 363,844. The browser rendered 60.099 seconds including the interruption overlap, reached and saved sample 1,440,000 of 1,440,000, and drained once. Maximum gap outside the requested pause was 1 ms. No unsolicited audio, underruns, overruns or packet discontinuities were reported. All 11 browser regression tests passed.
