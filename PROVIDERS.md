# Provider capability record

Protocol notes checked 2026-12-26. On 2026-12-28 a real Gemini 4 Live browser session verified Hindi playback with the test account. Account access, voice quality and available quota can vary.

| Check | Gemini Live 1 | Gemini 4 Live |
| --- | --- | --- |
| Exact stable ID | gemini-live-1 | gemini-4-live |
| Transport | v1beta BidiGenerateContent WSS, also Live Interactions outside this implementation | v1beta BidiGenerateContent WSS |
| Authentication | Server API key via x-goog-api-key upgrade header | Same header, verified during a live call |
| Speech | mono PCM signed LE16, 16 kHz up and 24 kHz down | same |
| Voice | Kore requested, language follows user | Hindi transcripts and rendered samples checked in Chromium |
| VAD over chosen WS | Automatic and explicit activityStart/activityEnd with automatic disabled documented | Both documented |
| Chosen mode | Continuous automatic VAD, 260 ms prefix and 850 ms silence, no frame resend | same |
| Functions | NON_BLOCKING declarations and WHEN_IDLE response scheduling in default thinking mode | same, avoid elevated thinking modes for scheduling |
| Limits | Free 5 RPM / 65k TPM / 20 RPD in published interactive table | Free 65k TPM, RPM and RPD listed as not set. Check account for availability |
| Lifetime | Uncompressed audio session 15 min, socket around 60 min, GoAway around 57 min, client inactivity 120 s | same |
| Recovery | slidingWindow, sessionResumption and latest resumable handle in memory | same |

[Overview](https://aistudio.google.com/docs/live-api), [model one](https://aistudio.google.com/docs/models/gemini-live-1), [model four](https://aistudio.google.com/docs/models/gemini-4-live), [raw transport](https://aistudio.google.com/docs/live-api/get-started-websocket), [capabilities](https://aistudio.google.com/docs/live-api/capabilities), [tools](https://aistudio.google.com/docs/live-api/tools), [session lifecycle](https://aistudio.google.com/docs/live-api/session-management), [Live schema](https://ai.google.dev/api/live), [quotas](https://aistudio.google.com/docs/rate-limits), [API keys](https://ai.google.dev/gemini-api/docs/api-key), [model metadata](https://ai.google.dev/api/models).

The raw tutorial uses a key in the query string. Katha uses the Google API key header only. If WebSocket authorization fails it stops. No URL fallback. The metadata check performs GET /v1beta/models/{id}. This cannot confirm Live authorization. Tool responses are linked by id and name. The next_section response waits for a database checkpoint. This depends on the model issuing the requested function and respecting turn boundaries. Nonblocking function calls can outlive speech interruption.

## NVIDIA hosted inference

[Hosted example and authentication](https://docs.nvidia.com/nemo/microservices/26.3.1/troubleshooting/guardrails.html) and [OpenAI-compatible hosted NIM](https://docs.nvidia.com/nim-operator/guardrail). Fixed origin https://integrate.api.nvidia.com/v1 with Authorization Bearer. GET /models returned HTTP 200 without a key in a local probe. A successful listing cannot validate a key. Before saving or replacing the NVIDIA key, Katha sends a fixed test prompt with a one-token output limit. It prefers the selected writer when listed, otherwise it checks a known chat model from the catalog. The check can use quota. A successful reply or an explicit output-length cutoff confirms access to that model. Quota, connectivity or model access errors prevent saving. Follow same-origin same-path next URLs or advertised cursors up to 50 pages. Capability labels based on the ID are hints. POST /chat/completions uses the explicitly selected model with system and user messages, max_tokens and stream true. No voice, VAD, tools, WS session or resumability used. Rate limits vary by account and model. No inference calls were made for documentation. Code surfaces numeric Retry-After and stops on HTTP errors.

Public discovery excludes Wikipedia. The NVIDIA research agent chooses tools as described below. Check factual material against the listed pages.



## Live scripture discovery

The nonblocking list_scripture_stories tool uses general web retrieval. The selected NVIDIA model plans queries and synthesizes answers from retrieved excerpts. Source links are returned to the authenticated browser.

### NVIDIA delegation and news

Generic delegate_task accepts task, web and news modes. The selected chat model is read on each handoff. Story jobs pin their model at enqueue. Chat uses bounded server-sent event parsing with non-streamed JSON compatibility. Only content fragments are returned. The MiniMax M3.1 Flash adapter requests disabled thinking as documented by [NVIDIA NIM](https://docs.nvidia.com/nim/large-language-models/2.1.4/get-started/advanced/get-started-minimax-m3-1-flash). Hosted availability and response time depend on the selected endpoint. The broad search tool uses Google Search, [Bing RSS](https://www.bing.com/search?format=rss&q=Chandrayaan-3) and [DuckDuckGo HTML](https://html.duckduckgo.com/html/) with Yahoo Japan for sparse results. All public interfaces can block automated access. Optional [Google Custom Search](https://developers.google.com/custom-search/v1/reference/rest/v1/cse/list) uses the [API key header](https://docs.cloud.google.com/docs/authentication/api-keys-use) and requires existing access. See README for availability. The implementation adapts the public [query refinement](https://help.openai.com/en/articles/9237897-searching-the-web-with-chatgpt) and [page reading](https://developers.openai.com/api/docs/guides/tools-web-search/) patterns using Katha's own Rust crawler and the selected NVIDIA writer. NVIDIA [Nemotron 3.5 Super VL](https://docs.nvidia.com/nim/large-language-models/2.0.13/get-started/advanced/get-started-nemotron-3.5-super-vl) uses enable_thinking false for latency.




For structured requests to Nemotron 3.5 Super VL, Katha requests JSON object output using response_format. See [NVIDIA structured generation](https://docs.nvidia.com/nim/large-language-models/1.5.0/structured-generation.html). A live test of the selected hosted endpoint accepted this setting. The application still validates returned fields and story evidence. Natural-language answers continue to use ordinary text.

The server now streams successive scripts through a nonblocking tool response using willContinue. See the Google [FunctionResponse reference](https://ai.google.dev/api/caching#FunctionResponse). The 15-passage prepared playback test used Gemini 4 Live. Both supported voice configurations passed the simulated transport check.

The shared Live setup uses 850 ms silenceDurationMs with automatic activity detection. Longer gaps trade response latency for fewer premature turn endings. See [Google Live activity detection](https://ai.google.dev/api/live#AutomaticActivityDetection). The browser also holds early replies during active speech.

## 2026-12-27 browser and document reader

The semantic search tool sends a public query to [Exa MCP](https://exa.ai/mcp) using its keyless web_search_exa tool. Public rate limits apply. A missing, throttled or unexpected result leaves the existing engines available. No subscription or billing was activated. The optional browser runs locally, uses the [Chrome DevTools Protocol Fetch domain](https://chromedevtools.github.io/devtools-protocol/tot/Fetch/) to intercept requests and reads the [accessibility tree](https://chromedevtools.github.io/devtools-protocol/tot/Accessibility/). Text PDFs are processed locally with [pdf-extract](https://docs.rs/pdf-extract/). The README describes resource limits and disable switches.

## 2026-12-27 workflow review

Checked [Gemini Live 1](https://aistudio.google.com/docs/models/gemini-live-1), [Gemini 4 Live](https://aistudio.google.com/docs/models/gemini-4-live), [Live tools](https://aistudio.google.com/docs/live-api/tools), [WebSocket messages](https://ai.google.dev/api/live) and [FunctionResponse fields](https://ai.google.dev/api/caching). The application keeps BidiGenerateContent v1beta, NON_BLOCKING declarations and correlated toolResponse messages with willContinue on streaming calls. Conversation and narration share the selected session. Server progress checks read SQLite without generating user turns.

The [NVIDIA Nemotron 3.5 Super VL guide](https://docs.nvidia.com/nim/large-language-models/2.0.13/get-started/advanced/get-started-nemotron-3.5-super-vl) documents tool-call parsing for packaged NIM deployments. Hosted model capabilities vary. Katha keeps the validated JSON decision loop over the selected chat endpoint for portability. Native forced function calls are not required or asserted for the hosted catalog. Only Rust executes validated actions.
