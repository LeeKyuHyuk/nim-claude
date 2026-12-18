# Provider Layer (`src/free_claude_code/providers/`)

> Biggest package: 137 files / ~23k lines across 26 subpackages. Providers own upstream
> HTTP, credentials, model discovery, and their own quirks — but **not** retry policy,
> which lives in the admission controller below.

## The provider contract

[`providers/base.py`](../../../src/free_claude_code/providers/base.py):

```python
class BaseProvider(ABC):
    # abstract
    async def cleanup() -> None
    async def list_model_infos() -> frozenset[ProviderModelInfo]
    def stream_messages(MessagesRequest, ProviderCall) -> AsyncIterator[StreamOutput]     # Anthropic
    def stream_responses(OpenAIResponsesRequest, ProviderCall) -> AsyncIterator[StreamOutput]
    # optional (default: raise InvalidRequestError)
    def stream_native_messages(NativeMessagesRequest, ...)   # passthrough to Anthropic-compatible upstreams
    def stream_chat(ChatRequest, ...)                        # raw Chat Completions passthrough
    def stream_gemini(GeminiRequest, ...)                    # Gemini passthrough
```

Notes:

- `ProviderConfig` is a frozen dataclass of resolved credentials/timeouts/proxy/logging
  flags — constructed by the runtime from catalog + settings, never read by providers
  directly from env.
- `HistoryModeCache` (constructor arg) carries server-lifetime history-mode suggestions
  per session key (see [history negotiation](#history-negotiation)).
- Providers **yield `StreamOutput`** — the same packet type used everywhere
  (see [core-protocols.md](core-protocols.md)).

## The class hierarchy: ownership vs behavior

The key structural idea: **"HTTP resource ownership" and "wire behavior" are separate
base classes**, so a family of providers shares one transport implementation and
overrides only its quirks.

```
BaseProvider
├── OpenAIChatProvider (openai_chat/provider.py)   ← owns httpx client + discovery
│     └── composes OpenAIChatBehavior (openai_chat/behavior.py)
│           ├── NvidiaNimChatBehavior → NvidiaNimProvider (nvidia_nim/client.py)
│           └── (per-provider profiles for ~30 Chat providers)
├── OpenAIResponsesProvider family (openai_responses/{presentation,transport}.py)
│     ├── openai_api/, open_router/, groq/, deepseek/, mistral/, kilo/, opencode/, …
│     └── OpenAICodexProvider (openai_codex/) — OAuth via ChatGPT subscription
├── AnthropicMessagesProvider family (anthropic_messages/{transport,wire,discovery,request_policy}.py)
│     └── anthropic/ (native passthrough), google_openai/, vertex/
├── GeminiProvider (gemini/client.py) — direct generateContent
├── GitHubCopilotProvider (github_copilot/) — via copilot SDK
└── custom.py — user-defined endpoints reusing FCC's existing wire transports
```

`OpenAIChatBehavior`'s docstring states the pattern plainly: *"Default Chat behavior;
exceptional providers override only their quirks."* An `OpenAIChatProfile` (declarative
data) parameterizes body building, reasoning, and usage parsing; a subclass only needs
to override the methods where a provider misbehaves.

## Declarative catalog + factory

- [`config/provider_catalog.py`](../../../src/free_claude_code/config/provider_catalog.py)
  — the **neutral provider catalog**: IDs, default base URLs (owned here as
  `*_DEFAULT_BASE` constants), credential attribute names, proxy and capability
  metadata. Deliberately free of provider-implementation imports (enforced by contract
  tests).
- [`providers/runtime/factory.py`](../../../src/free_claude_code/providers/runtime/factory.py)
  — `create_provider()` builds a provider from a descriptor plus declarative
  `OPENAI_CHAT_PROFILES`; truly exceptional providers get hand-written adapters
  registered as `ProviderFactory` callables (openai, github_copilot — see
  `runtime/bootstrap.py` for the loader injection).
- [`providers/runtime/config.py`](../../../src/free_claude_code/providers/runtime/config.py)
  — resolves `ProviderDescriptor` + `Settings` + `api_key_number` → `ProviderConfig`
  (credential via `selected_api_key`).
- [`providers/runtime/discovery.py`](../../../src/free_claude_code/providers/runtime/discovery.py)
  — model-list discovery with background refresh and friendly `_FAILURE_MESSAGES`
  (proxy rejection, local server down, …).
- [`providers/runtime/model_cache.py`](../../../src/free_claude_code/providers/runtime/model_cache.py)
  — `ProviderModelCache`: model-metadata cache so the picker works before first use.
- [`providers/model_listing.py`](../../../src/free_claude_code/providers/model_listing.py)
  — parsing/merging of provider `/models` pages (`merge_model_list_pages`,
  `validate_model_list_page`, `model_infos_from_ids`).

## Instance lifecycle: `ProviderRuntime`

[`providers/runtime/runtime.py`](../../../src/free_claude_code/providers/runtime/runtime.py):

- Providers are cached per `(provider_id, api_key_number)` — `ProviderClientKey`.
- `resolve_provider(provider_id, key_number)` → cached or constructed `BaseProvider`
  (async construction lock); `is_cached()` for diagnostics; `cleanup()` closes all.
- Construction is lazy: a provider is built on first request for it, so unused providers
  cost nothing. OAuth-backed providers (openai, github_copilot) inject their
  `AuthManager` via loader callables from the bootstrap composition root.

## Admission control — the reliability core

[`providers/admission.py`](../../../src/free_claude_code/providers/admission.py) (1155 L)
implements a **circuit-breaker + coordinated-retry system per (credential, model)**:

- `ProviderAdmissionController` (created per provider credential): normal attempts pass
  a `StrictSlidingWindowLimiter` (default 40 req/60 s — the same limit family as the
  NIM free tier) and a concurrency bulkhead (`max_concurrency=5`).
- `ProviderExecution` — owns **one logical operation** (generation, continuation, or
  model discovery) with a physical-attempt budget (`max_attempts`). States:
  `active / succeeded / failed / abandoned`.
- **Recovery episodes**: the first shared transient failure for a model opens one
  `_RecoveryEpisode`; concurrent callers *wait on that episode* instead of each running
  independent retry loops (this is what keeps a burst of Claude Code requests from
  stampeding a rate-limited provider). One logical execution owns its half-open probes.
- `ProviderAttempt` — one physical call inside an execution; carries the
  `StreamDeliveryState` so the controller knows what was already emitted.
- `ProviderFailureDecision {retryable, retry_allowed, error}` — immutable per-failure
  verdict; `ProviderCorrectionAction.RETRY/FINAL` governs whether deterministic request
  corrections may consume another attempt.

Supporting policy types (all frozen dataclasses — pure decision objects):

- [`providers/recovery_policy/decision.py`](../../../src/free_claude_code/providers/recovery_policy/decision.py)
  — `on_failure(FailedAttempt, EpisodeView)` returns a `Transition`:
  `Retry / FailFromEpisode / StartCooldown / OpenEpisode / RearmProbe / Wait / Exhaust /
  GiveUp`. **The entire retry/circuit-breaker policy is a pure function** returning
  declarative transitions — trivially unit-testable.
- `recovery_policy/timing.py` — `RecoveryTiming(base_delay, max_delay, jitter)` +
  `retry_delay()` exponential backoff and `retry_after_seconds()` (parses
  `Retry-After` headers).
- [`providers/failure_classification/`](../../../src/free_claude_code/providers/failure_classification/)
  — `classify(exc) → FailureVerdict` merges evidence from `ExecutionFailure` kinds,
  OpenAI SDK errors, HTTP statuses, and transport errors (`evidence.py`: transient/auth
  status extraction, overload detection, invalid-request detection).
- [`providers/canonical_failures.py`](../../../src/free_claude_code/providers/canonical_failures.py)
  — canonical messages/statuses (`overloaded_provider_failure()` → 529,
  `context_window_exceeded_provider_failure()`) and `ProviderFailureOverride` — a hook
  letting a provider map its own raw failures *before* generic classification.

### Attempt loop and request correction

- [`providers/attempt_loop/`](../../../src/free_claude_code/providers/attempt_loop/) —
  the generic physical-attempt driver (`AttemptPlan`, `TransportAttempt`,
  `_Shell`); per-iteration outcomes are `Retry / Continue / Handoff / Fail`.
  `FailureReporting` feeds failures back to admission.
- [`providers/request_correction/`](../../../src/free_claude_code/providers/request_correction/)
  — **deterministic self-healing**: on provider rejections, a `RequestCorrector` applies
  `CorrectionStep`s (e.g. reasoning-parameter fixes) built from `Lesson`s (declarative
  per-provider knowledge of "this provider rejects X"), producing a corrected request
  that may consume exactly one more attempt (`ProviderCorrectionAction`).
- [`providers/reasoning_compatibility.py`](../../../src/free_claude_code/providers/reasoning_compatibility.py)
  — decides whether a provider/model supports the requested reasoning policy and what
  to do when it doesn't (one source of correction lessons).
- [`providers/stream_failure_resolution/decision.py`](../../../src/free_claude_code/providers/stream_failure_resolution/decision.py)
  — pure decision helpers for mid-stream failures: `is_hidden_stop()`,
  `repairs()`, `can_restart()`, `next_step()` — given stage (`Stage`), what repair
  (`Repair`) is legal at this point of delivery.
- [`providers/history_replay.py`](../../../src/free_claude_code/providers/history_replay.py)
  and [`providers/continuation.py`](../../../src/free_claude_code/providers/continuation.py)
  — the provider-side half of mid-stream failover: negotiate readable history, build
  continuation requests, and splice replacement output (mechanics documented in
  [core-protocols.md](core-protocols.md)).

### Shared HTTP utilities

- [`providers/http.py`](../../../src/free_claude_code/providers/http.py) — response
  close helpers that never let cleanup override an established outcome
  (`close_provider_stream` swallows close-time errors while preserving the active
  failure), a recurring correctness trap in streaming code.
- [`providers/stream_read.py`](../../../src/free_claude_code/providers/stream_read.py),
  [`providers/endpoint.py`](../../../src/free_claude_code/providers/endpoint.py) +
  `endpoint_types.py` — SSE line reading and endpoint normalization.
- [`providers/credential_validation.py`](../../../src/free_claude_code/providers/credential_validation.py)
  — credential checks used by Admin UI key testing.
- [`providers/failure_reporting.py`](../../../src/free_claude_code/providers/failure_reporting.py)
  — uniform failure reporting/diagnostics hook.
- [`providers/openai_client.py`](../../../src/free_claude_code/providers/openai_client.py)
  + [`providers/openai_stream.py`](../../../src/free_claude_code/providers/openai_stream.py)
  — shared OpenAI-SDK client construction and stream adaptation.
- `recovery_errors.py` — `ProviderRecoveryExhausted` (raised when attempts are spent).

## Provider quirk examples (why per-provider code exists)

- **nvidia_nim/** — `NvidiaNimProvider(OpenAIChatProvider)` with `NvidiaNimChatBehavior`:
  detects context-window exhaustion and "degraded function" bodies in NIM error shapes
  (`client.py`), strips `chat_template` extra-body fields on retry (`retry.py`), and
  **sanitizes/aliases tool-schema property names** that NIM rejects
  (`tool_schema.py` — reversible aliasing so tool calls still match). Also hosts the
  NIM voice transcriber (`voice.py`, NVIDIA Riva ASR client).
- **openai_codex/** — full OAuth login flow (`auth.py`, `login.py`) against ChatGPT
  subscription accounts; provider speaks the Responses API through that auth.
- **github_copilot/** — Copilot SDK + GitHub OAuth (`auth.py`), model listing from the
  subscription.
- **anthropic/** — native Messages passthrough (`native.py` in core) so real Anthropic
  keys keep thinking signatures and server tools losslessly.
- **vertex/** — Google Application Default Credentials instead of API keys;
  **cloudflare/** — token + account ID pair; **lmstudio/** — local discovery with
  endpoint health shown in the Admin UI.

## Design lessons for a rewrite (see also [design-lessons.md](design-lessons.md))

1. **Split ownership from behavior.** `XProvider` (HTTP client, discovery, caching) +
   `XBehavior` (body building, quirks) + declarative profiles scales to 60 providers
   without 60 bespoke clients.
2. **Pure-function retry policy.** `on_failure(attempt, episode) → Transition` with
   frozen dataclasses means the entire circuit-breaker behavior is testable without
   async machinery, and the controller is just an interpreter of transitions.
3. **Coordinate retries, don't multiply them.** Recovery episodes shared per
   (credential, model) with half-open probes are what make N concurrent user requests
   behave like 1 polite upstream client during an outage.
4. **Deterministic request correction is a first-class retry reason**, separate from
   backoff retries — with its own budget (`ProviderCorrectionAction`).
5. **Providers must be able to veto generic classification** (`ProviderFailureOverride`)
   — provider-specific error shapes are mapped where the knowledge lives.
