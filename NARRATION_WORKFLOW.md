# Long-form narration workflow

## New stories

1. Resolve the brief, duration, language and style. Research factual requests once and retain the sources for retries. Original fiction skips retrieval. Supplied verbatim readings bypass rewriting.
2. Estimate the whole manuscript budget from the requested pace and comparable verified recordings. Request one continuous narrative. When a long fictional draft needs expansion, divide a complete short story into consecutive excerpts. Each sentence belongs to one excerpt. Keep adjacent prose and later events out of the expansion prompt. For larger plans and factual work, use a shared arc and scoped evidence.
3. Check word count, sentence completion, repeated sentences and overlapping phrases. Review the complete story for progression, one ending and relevant evidence. Validate references against retrieved passages. Keep drafts private in the job record during review.
4. Publish the ready status and all ordered playback passages in one transaction owned by the active writer. A cancellation, lost lease or failed insert must expose no partial story. Jobs with previously published sections retain the earlier workflow to protect playback history.
5. Send only approved narration to the selected Gemini voice. Internal playback divisions support buffering, transcript checks, seeking and resumption. Normal playback requires no further writing. Actual duration and word accuracy must be measured separately.

## Draft recovery and source reuse

For a coordinated draft, the writer assigns relative scene weights and distributes remaining words after each movement. Invalid weights fall back to equal shares. It saves the shared arc and completed prose privately. The editor may suggest optional sentences for a short cut, add detail between existing paragraphs, or replace specified paragraphs. The full manuscript must pass review after any edits. Only approved text goes to the narrator. Saved drafts and rate-limit recovery are scoped to the job.

The writer can reuse recent public scripture or mythology evidence from an approved story when the source, request, brief, language and duration match exactly. The maximum age is 24 hours from original job creation. Reused sources cannot refresh that window. Documents and fiction are excluded. A match avoids another search but still requires a fresh review.

For a long fiction draft, the editor receives only the paragraphs it may change and read-only context for each. It can correct mixed scripts, remove an event told twice or replace a recap with the next action. A change outside the allowed positions invalidates the edit. Missing detail can be written into specific gaps between actions. The writer runs repetition and duration checks again before the final continuity review. These edits never run on a word-for-word reading or change an already published story.

## Continuous playback

Continuous is the default for new requests. A saved Precise Duration preference and existing jobs keep their original modes. During preparation the screen shows the section being recorded. The wait can take as long as the story or longer.

1. Verify each recording against the approved manuscript before releasing any story audio. In Continuous mode, wait for the provider turn to finish before rejecting a divergent opening. An early retry can interrupt the current take and mix late packets into the retry. A partial take must match the entire spoken prefix before the narrator can pick up at the missing text. On resume, check the voice, section sequence, sample counts and recording lengths again. Record missing sections before starting playback.
2. Measure the complete recording, apply at most ten percent tempo correction with pitch preservation, and send the section start times and measured duration to the browser. Use the reported time for playback progress. A worker adjusts the tempo while the session continues to receive microphone input. Pausing or seeking discards any outstanding result from the previous playback position.
3. Send about twenty seconds of audio ahead of the listening position. The worklet plays adjacent sections from the same queue. Keep listening for commands without lowering the volume or pausing on ambient sound. An explicit pause flushes the buffer. Resume at the last sample reported as played.
4. During a voice service outage, the local server keeps sending prepared audio and handles Pause and Resume. A brief browser socket outage can use the remaining device buffer. Once reconnected, validate the job, voice and timing and send the next packet after the buffered position. Only the heard position updates History.
5. At the end, wait for the worklet to drain and the device latency to clear before acknowledging the last packet. Do not ask the listener to continue. Closing the tab, browser audio suspension, an explicit sleep timer or an outage longer than the local buffer can still interrupt playback.

History reports drafted scenes, published sections, verified recordings for the selected voice and the heard cursor separately. A listener can rejoin preparation before the first section is published. Rejoining uses the existing job. Only an explicit replay of a finished story starts a new listening pass from zero.

## Playback recovery

1. Deliver approved passages in order. On a divergent opening, discard only unreleased output. If the streaming tool stops producing the requested reading, submit the actual unread script to the selected Live model as a labeled application text payload. If rejected readings persist, reconnect without the faulty session context. Discard old tool IDs and restore the heard position and retained audio first. In a fresh session continue through the application text path. If recovery is exhausted, save progress and pause. If the saved cursor is at a completed boundary and the following reading was never heard, proceed to that reading. Never invent a tool call. Respect real user interruptions, pause, stop, cancellation and model changes.
2. If verified progress is no longer possible, preserve the position, explain the cause and expose recovery. Never silently skip a passage or claim completion on a partial story.

3. The browser separates temporary replies from story samples. A live reply must finish generating and drain before suspended narration can play. An explicit cut or flush clears both queues. Recovery then uses the stored playback position.
4. The first played position after explicit navigation records the beginning of the current listening window. The question context excludes skipped words and unaligned prefixes. History from older versions has no reliable skip boundaries.
5. One server owns a data directory at a time. Independent test servers need distinct data directories and may request an ephemeral port with `KATHA_PORT=0`.

## Acceptance
Test replay of the failed transitions, a deliberate adjacent-event overlap, near-duplicate Hindi, undersized drafts, stale job ownership, and interrupted transport. Check measured audio separately from word estimates. A live pass requires every section in order, one ending, no manual intervention and rendered narration within ten percent of the request. Report pauses, unavailable providers and unverified output separately. Simulated replies cannot establish live performance.
