# Katha workflow implementation review

## Scope

I traced story acceptance, retrieval, writing, publication, Gemini delivery, browser playback, interruptions, and saved progress. I reviewed the changed paths in detail and ran compilation, lint, automated tests, and isolated provider checks. This was a workflow review, with no independent audit of every line, external dependency, or physical device.

## Changes and review findings

| Area | Finding and action |
| --- | --- |
| Story writing | A long-story prompt asked for both the entire story and a single scene. The scene request now gets the local action, prior prose and selected evidence. The planner owns the larger arc and weighted scene budgets. The reviewer sees the entire candidate without earlier drafts. |
| Continuity | Repeated spans can cross separated paragraphs. Rust identifies paragraph numbers and restricts focused edits to affected positions. Long evidence-based drafts also exclude common publisher promotions. Word and repetition checks run again before editorial approval. Paraphrased recaps still require a reliable editorial verdict. |
| Timing | The writer calibrates against comparable verified readings, redistributes remaining words and reserves time for later actions. The word tolerance rounds to a whole word. Audio duration is measured independently. Gemini can still read faster or slower than requested. |
| Recovery | The job retains private drafts for repair. Large expansions are divided into smaller requests. The shorter-story editor nominates optional sentences before Rust chooses a subset by word count. All edits are reviewed before atomic publication. Running two servers against the same directory could reset an active lease. A process lock now protects startup recovery. |
| Research | Approved public scripture and mythology research may be reused for an exact match for up to 24 hours. Source, language, duration, request and brief must match. Reuse does not reset the age. Documents and private readings are excluded. The same-job retry path preserves sources independently. |
| Browser audio | One worklet renders a single audible stream. A temporary reply can hold a story queue and its fractional sample cursor. A provider turn boundary and audio drain are both required before handing playback back. Cuts clear both queues and invalidate delayed packets. Explicit interruption still uses server-side checkpoint recovery. |
| Heard context | Migration 0008 adds the start of the heard interval. After explicit navigation the first playback acknowledgement resets that window. Old acknowledgements are ignored. Aligned words before the start are excluded, as are references covering a skipped prefix. Old recordings have no historical skip boundaries. |
| Operations | The browser shows preparation stages and scene counts when available. Credentials and original user history stayed separate from test jobs. No provider or model switch was introduced. |

## Continuous playback checks on 2026-12-28

The new default for new requests is Continuous. The recording is checked before playback begins. Playback reads from local storage while the live connection handles listener commands. The browser reports heard samples separately from queued samples and confirms the end after the device drains.

- All 142 enabled Rust tests, 20 audio checks and nine Playwright tests passed. Eleven optional Rust checks were skipped. The release build, format checks, Clippy, TypeScript and web lint passed.
- In an isolated Chromium call, Gemini 4 Live recorded a supplied 3,262-word Hindi story for a 20-minute request. Preparation took 20 minutes 59 seconds. All 20 transcript checks finished before playback. The browser played 18 minutes 24 seconds in order with a largest measured gap of 3 ms, zero buffer errors, one ending, no manual recovery and a saved position exactly matching the final sample.
- The first long run missed the separate two-second acknowledgement target at 5.75 seconds. A writer renewal could block its own transaction. The session also awaited diagnostic writes during voice delivery. Both paths now run independently. Regression tests hold the only database connection during the relevant operations.
- The rebuilt app then passed a fresh one-minute NVIDIA and Gemini 4 Live test. The first reading failed transcript validation and retried before playback. The spoken acknowledgement took 630 ms. The rendered recording was 60 seconds long. The pause took effect 521 ms after the spoken command clip ended. Pause and resume both reported sample 349,184 and playback reached sample 1,440,000 once.
- Browser tests used muted output and a virtual microphone. The command test supplied speech recordings through microphone capture. These measurements cover the browser rendering path. They do not measure physical speaker latency, room acoustics or iPhone Safari.

## Earlier checks before Continuous playback

- The Rust suite passed 127 enabled tests. Eleven were ignored. Formatting and Clippy with warnings denied passed.
- The browser client passed lint and the production build. The audio suite passed 18 tests, including accelerated playback, echo, interruptions, separate reply playback and a delayed packet during a reply. All seven Playwright checks passed.
- A real Chromium session used Gemini 4 Live and NVIDIA with an isolated copy of a short story job. The saved draft passed review after retry. The test used typed input, a silent synthetic microphone and muted output. Playback began at 16.468 seconds. It rendered 54.577 seconds for a one-minute request. Resume differed by 2,085 samples at 24 kHz, about 87 ms. The transcript verified and the final cursor reached sample 1,309,204 exactly once. The harness failed the startup and gap targets. No separate acknowledgement was measured for this resume request. A rejected unrelated reading and automatic recovery caused a 2.946-second gap. There were no reported queue overruns or underruns.
- The long test used an isolated copy of research for a 20-minute Hindi Samudra Manthan story. It exercised NVIDIA drafting and revision, with no new web retrieval. The first long draft with weighted scenes reached 2,709 words before an output limit. Subsequent live runs exposed premature retelling and publisher text. The next draft reached 3,286 words but repeated late events. Rust withheld it. The next retry used that saved draft.

- After localized repair the 3,241-word candidate passed the local checks. Whole-story review flagged paraphrased retelling and missing actions. NVIDIA hit its output limit while editing. Zero passages from the unapproved manuscript were published. The subsequent change to request at most four specific paragraph edits passed a regression test. It has not been validated against a live 20-minute story.

## Remaining risks

The earlier 20-minute factual story exposed a separate research and editorial risk. Keep full review enabled. A new draft may still fail when a source is too thin, a model repeats an event in different words or the provider times out. Quick Start can have recovery gaps. Continuous shifts recording and retries into preparation, which can take longer than the story itself. A suspended browser audio device or a prolonged loss of the local server can interrupt playback. Speech transcription is an approximation. Test with real speech, device switching and iPhone Safari before relying on hands-free recovery.

Older stories with previously published text retain their old writer. No feature for altering an approved ending or changing an active story's length was added. The existing job and playback generation remain the unit of replacement. A complete history of all discontinuous listening intervals is not stored. Shared-user separation across multiple accounts is outside this personal app's model.

## Local verification

Run the automated checks from the repository root in PowerShell. Stop any running instance of the release executable before rebuilding it on Windows.

```powershell
Set-Location D:\Story_App
$env:Path = "$HOME\.cargo\bin;$env:Path"
cargo fmt --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline
Set-Location web
npm.cmd run lint
npm.cmd test
npm.cmd run build
Set-Location ..
cargo build --release --locked --offline
Set-Location web
npm.cmd run e2e
Set-Location ..
.\target\release\katha.exe
```
