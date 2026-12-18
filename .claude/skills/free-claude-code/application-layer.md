# Application Layer (`src/free_claude_code/application/`)

> 26 files / ~5.7k lines. Use-case orchestration: turn a routed request into a composed
> provider stream. Knows about routing, fallback, reasoning, and recovery — but **not**
> about HTTP or SSE framing (that's `api/`) or upstream clients (that's `providers/`).

## Execution: `ProviderExecutor`

[`application/execution.py`](../../../src/free_claude_code/application/execution.py) —
the heart of request execution, shared by *all* inbound API adapters.

- One method per wire dialect: `stream_native_messages`, `stream_messages`,
  `stream_responses`, `stream_gemini`, `stream_chat` — each builds a dialect-specific
  `open_candidate(index, candidate, continuation)` closure and hands it to the shared
  `_response_stream()` composer.
- **The `open_candidate` closure is the unit of failover**: it resolves the provider
  instance (`await provider_resolver(provider_id, api_key_number)`), rewrites the
  request's model to the candidate's (`routed.request.with_model(target.provider_model)`),
  and opens that provider's stream with a `ProviderCall`.
- `_response_stream()` (execution.py:409) does the cross-cutting work for every
  dialect: emits routing trace events (`stage="routing"`, resolved route details),
  ingress request traces, optional raw-payload debug logging, and wraps the candidate
  stream in `traced_async_stream(...)` with egress completion/interruption events.
- Everything converges on **`stream_model_candidates(candidates, open_candidate, ...)`**
  from `model_fallback/` — the fallback engine described below.
- `ProviderCall` ([`ports.py`](../../../src/free_claude_code/application/ports.py)) is
  the per-request inputs every provider stream receives: `request_id`,
  `response_model`, `reasoning: ReasoningPolicy`, `input_tokens`,
  `request_headers` (repr-excluded — they carry client credentials),
  `model_info`, and `continuation: ContinuationSeed | None`.

## Model routing

[`application/routing.py`](../../../src/free_claude_code/application/routing.py) —
`ModelRouter.resolve(claude_model_name) → ResolvedModelRoute`:

1. **Direct provider model**: gateway model IDs (see
   [core-protocols.md](core-protocols.md), `gateway_model_ids.py`) decode reversibly to
   `provider/model` pairs; the `claude-3-freecc-no-thinking*` prefix forces reasoning
   off (Claude Code's client-side capability heuristic).
2. Otherwise `_resolve_model_ref()` maps the incoming name (Fable/Opus/Sonnet/Haiku
   tiers, configured `MODEL*` settings) to a `provider_model_ref`.
3. `_fallback_targets(primary)` appends the globally configured `settings.model_fallbacks`
   (each with its own `reasoning` preference and `api_key_number`), deduplicating the
   primary.
4. Result: `ResolvedModelRoute { original_model, primary: ProviderModelTarget,
   fallbacks: tuple[ProviderModelCandidate, ...], reasoning_preference }`.

`Routed*Request` wrappers (`RoutedMessagesRequest`, `RoutedNativeMessagesRequest`,
`RoutedResponsesRequest`, `RoutedGeminiRequest`, `RoutedChatRequest`,
`RoutedTokenCountRequest`) pair the request with its resolved route so dialect adapters
can't mix them up. `supports_native_messages(provider_id)` gates passthrough mode.

## Model fallback engine (mid-stream failover)

[`application/model_fallback/`](../../../src/free_claude_code/application/model_fallback/)
— four files, cleanly split:

- **`decision.py`** — *pure* decision function `next_step(failure, content_released,
  prefix, seed, has_next) → Fail | Handoff | Fallback(seed, action, reason)`.
  Inputs are exactly "what the client has received" (`DeliveredPrefix`) and "what the
  failed candidate left behind" (`CandidateFailure.context: StreamFailureContext`,
  `retryable`, `produced_output`). It consults `assess_recovery()` from
  `core/stream_recovery.py`:
  - No stream evidence + nothing released → **Restart** next candidate cleanly.
  - Stream evidence + delivered prefix → **Continue** with a `ContinuationSeed`
    (the replacement provider replays the delivered prefix, then continues).
  - Client already received tool calls that the failure strands → **Handoff**
    (end the response so the client can act on its released tool calls).
  - No next candidate → `Fail` (surface the failure).
- **`runner.py`** — `stream_model_candidates()`: the async engine that interprets the
  decision; opens candidate 0, on failure calls `next_step`, splices continuation
  seeds into the replacement's stream (via core continuation machinery), and yields
  one seamless `StreamOutput` sequence upward.
- **`types.py`** — `WireApi`, `CandidateStreamOpener` protocol, etc.
- **`traces.py`** — structured fallback trace events (`trace_fallback_started`,
  `trace_fallback_selected`) so the Admin UI/logs can show which model actually
  served a request.

```
Candidate 0 (provider A) ──frames──▶ client
     │ fails mid-stream (tool call half-emitted)
     ▼
next_step(...) → Fallback(seed=ContinuationSeed(prefix=delivered))
     ▼
Candidate 1 (provider B): replay prefix ∥ continue remainder ──▶ same client stream
```

## Reasoning resolution

[`application/reasoning.py`](../../../src/free_claude_code/application/reasoning.py) —
"Resolve client reasoning input and FCC configuration exactly once." Functions like
`client_reasoning_policy` / `client_chat_reasoning_policy` /
`client_responses_reasoning_policy` merge the client's effort/budget with the global
`ReasoningPreference` (Off/From client/Low…Max, plus tier-specific Inherit) into the
`ReasoningPolicy` handed to providers; `prepare_fallback_request` /
`resolve_fallback_reasoning` re-resolve for fallback candidates (each fallback has its
own preference: Inherit keeps the original, Client trusts the agent's request).
Underlying semantics live in `core/reasoning.py`.

## Other use-case modules

| Module | Purpose |
| --- | --- |
| [`model_catalog.py`](../../../src/free_claude_code/application/model_catalog.py) | Model inventory & presentation order independent of clients: merges discovered provider models + configured refs; `split_provider_model_ref`, `configured_chat_model_refs`. Feeds both the Admin UI dropdown and the `/v1/models` endpoint views. |
| [`model_metadata.py`](../../../src/free_claude_code/application/model_metadata.py) | `ProviderModelInfo` — frozen metadata (capabilities) attached to provider calls. |
| [`response_collection.py`](../../../src/free_claude_code/application/response_collection.py) | "Collect one replaceable private response without claiming public delivery" — records what a provider produced for diagnostics/messaging without interfering with the public stream. |
| [`session_events.py`](../../../src/free_claude_code/application/session_events.py) | Bounded in-process fan-out for observable session state changes (used by messaging/code sessions). |
| [`readiness.py`](../../../src/free_claude_code/application/readiness.py) | `InitializationWait` — startup wait budgets (30 s default) owned by longer-lived services; requests fail deterministically instead of hanging during boot. |
| [`errors.py`](../../../src/free_claude_code/application/errors.py) | `ApplicationError` hierarchy (`InvalidRequestError`, `UnknownProviderError`, …) — request/readiness failures distinct from finalized upstream `ExecutionFailure`s. |
| [`code_sessions/`](../../../src/free_claude_code/application/code_sessions/) | `CodeService` (+ `models/ports/state`) — native browser "Code sessions": create/list/steer coding-agent sessions persisted in SQLite, executed through harnesses (Codex app-server protocol lives in `runtime/codex_*.py`). HTTP surface: `api/code_sessions_routes.py`. |
| [`web_tools/`](../../../src/free_claude_code/application/web_tools/) | Web search/fetch service (`service.py`, `request.py`, `ports.py`) backing server-tool emulation for providers lacking native web tools; results rendered as Anthropic server-tool SSE (see core-protocols.md). |
| [`connected_accounts.py`](../../../src/free_claude_code/application/connected_accounts.py) | OAuth account status aggregation for Admin UI. |

## Design lessons for a rewrite (see also [design-lessons.md](design-lessons.md))

1. **One executor, many dialects.** Every dialect method reduces to: build an
   `open_candidate` closure + call the shared composer. Adding a 5th wire dialect
   touches one file.
2. **Keep failover decisions pure.** `next_step()` takes delivery evidence in and
   returns a declarative step — the async runner is a dumb interpreter. This is the
   difference between debuggable and undebuggable failover.
3. **Fallback is stream-surgery, not re-request.** The ContinuationSeed/DeliveredPrefix
   design lets a request survive provider death *after* the client already saw tokens —
   most proxies simply 500 at that point.
4. **Routing and reasoning are resolved once, up front**, into frozen value objects
   (`ResolvedModelRoute`, `ReasoningPolicy`) threaded immutably through the whole call.
