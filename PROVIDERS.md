# Provider capability record

Checked 2026-12-26. These are protocol and documentation checks. The account, selected model, supported languages, live voice and quota still need in-account verification.

| Check | Gemini Live 1 | Gemini 4 Live |
| --- | --- | --- |
| Exact stable ID | gemini-live-1 | gemini-4-live |
| Transport | v1beta BidiGenerateContent WSS, also Live Interactions outside this implementation | v1beta BidiGenerateContent WSS |
| Authentication | Server API key via x-goog-api-key upgrade header, unverified against live account | Same |
| Speech | mono PCM signed LE16, 16 kHz up and 24 kHz down | same |
| Voice | Kore requested, language follows user. Hindi and code-switch quality untested | same |
| VAD over chosen WS | Automatic and explicit activityStart/activityEnd with automatic disabled documented | Both documented |
| Chosen mode | Continuous automatic VAD, 260 ms prefix and 450 ms silence, no frame resend | same |
| Functions | NON_BLOCKING declarations and WHEN_IDLE response scheduling in default thinking mode | same, avoid elevated thinking modes for scheduling |
| Limits | Free 5 RPM / 65k TPM / 20 RPD in published interactive table | Free 65k TPM, RPM and RPD listed as not set. Check account for availability |
| Lifetime | Uncompressed audio session 15 min, socket around 60 min, GoAway around 57 min, client inactivity 120 s | same |
| Recovery | slidingWindow, sessionResumption and latest resumable handle in memory | same |

[Overview](https://aistudio.google.com/docs/live-api), [model one](https://aistudio.google.com/docs/models/gemini-live-1), [model four](https://aistudio.google.com/docs/models/gemini-4-live), [raw transport](https://aistudio.google.com/docs/live-api/get-started-websocket), [capabilities](https://aistudio.google.com/docs/live-api/capabilities), [tools](https://aistudio.google.com/docs/live-api/tools), [session lifecycle](https://aistudio.google.com/docs/live-api/session-management), [Live schema](https://ai.google.dev/api/live), [quotas](https://aistudio.google.com/docs/rate-limits), [API keys](https://ai.google.dev/gemini-api/docs/api-key), [model metadata](https://ai.google.dev/api/models).

The raw tutorial uses a key in the query string. Katha uses the Google API key header only. If WebSocket authorization fails it stops. No URL fallback. The metadata check performs GET /v1beta/models/{id}. This cannot confirm Live authorization. Tool responses are linked by id and name. The next_section response waits for a database checkpoint. This depends on the model issuing the requested function and respecting turn boundaries. Nonblocking function calls can outlive speech interruption.

## NVIDIA hosted inference

[Hosted example and authentication](https://docs.nvidia.com/nemo/microservices/26.3.1/troubleshooting/guardrails.html) and [OpenAI-compatible hosted NIM](https://docs.nvidia.com/nim-operator/guardrail). Fixed origin https://integrate.api.nvidia.com/v1 with Authorization Bearer. GET /models returned HTTP 200 without a key in a local probe. A successful listing cannot validate a key. Follow same-origin same-path next URLs or advertised cursors up to 50 pages. Capability labels based on the ID are hints. POST /chat/completions uses the explicitly selected model with system and user messages, max_tokens and stream true. No voice, VAD, tools, WS session or resumability used. Rate limits vary by account and model. No inference calls were made for documentation. Code surfaces numeric Retry-After and stops on HTTP errors.

Search uses [MediaWiki generator search](https://www.mediawiki.org/wiki/API:Search) with [plain text extracts](https://www.mediawiki.org/wiki/Extension:TextExtracts). No other key required. Only the query is sent to Wikimedia. Sources are untrusted. Check factual material against the listed pages.



## Live scripture discovery

The nonblocking list_scripture_stories tool uses general web retrieval. The selected NVIDIA model plans queries and synthesizes answers from retrieved excerpts. Source links are returned to the authenticated browser.

### NVIDIA delegation and news

Generic delegate_task accepts task, web and news modes. The selected chat model is read on each handoff. Story jobs pin their model at enqueue. Chat uses bounded server-sent event parsing with non-streamed JSON compatibility. Only content fragments are returned. The MiniMax M3.1 Flash adapter requests disabled thinking as documented by [NVIDIA NIM](https://docs.nvidia.com/nim/large-language-models/2.1.4/get-started/advanced/get-started-minimax-m3-1-flash). Hosted availability and response time depend on the selected endpoint. On 2026-12-26 search moved to [DuckDuckGo HTML](https://html.duckduckgo.com/html/). A sparse result triggers [Bing RSS](https://www.bing.com/search?format=rss&q=Chandrayaan-3) search. Both interfaces may change or throttle requests. NVIDIA [Nemotron 3.5 Super VL](https://docs.nvidia.com/nim/large-language-models/2.0.13/get-started/advanced/get-started-nemotron-3.5-super-vl) uses enable_thinking false for latency.




For structured requests to Nemotron 3.5 Super VL, Katha requests JSON object output using response_format. See [NVIDIA structured generation](https://docs.nvidia.com/nim/large-language-models/1.5.0/structured-generation.html). A live test of the selected hosted endpoint accepted this setting. The application still validates returned fields and story evidence. Natural-language answers continue to use ordinary text.

The server now streams successive scripts through a nonblocking tool response using willContinue. See the Google [FunctionResponse reference](https://ai.google.dev/api/caching#FunctionResponse). The 15-passage prepared playback test used Gemini 4 Live. Both supported voice configurations passed the simulated transport check.

The shared Live setup uses 850 ms silenceDurationMs with automatic activity detection. Longer gaps trade response latency for fewer premature turn endings. See [Google Live activity detection](https://ai.google.dev/api/live#AutomaticActivityDetection). The browser also holds early replies during active speech.
