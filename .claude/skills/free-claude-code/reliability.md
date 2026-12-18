# Reliability Model (cross-cutting)

FCC's headline feature is *"keep coding through provider outages."* This doc maps the
whole resilience stack in the order defenses are encountered.

## Layer 1 — Admission (before the request leaves)

[`providers/admission.py`](../../../src/free_claude_code/providers/admission.py), per
provider credential:

- **Strict sliding-window rate limit** (`StrictSlidingWindowLimiter`,
  [core/rate_limit.py](../../../src/free_claude_code/core/rate_limit.py)): default
  40 req/60 s, enforced as an async context manager around every physical call.
- **Concurrency bulkhead**: `max_concurrency=5` parallel upstream calls per
  credential (`ProviderCapacityLimiter`).
- **Coordinated recovery episodes** (circuit breaker): first shared transient failure
  for a model opens one episode; concurrent callers await that episode instead of
  running their own retry loops; half-open probes re-arm it. Episode state machine
  transitions are pure functions in
  [`recovery_policy/decision.py`](../../../src/free_claude_code/providers/recovery_policy/decision.py)
  (`OpenEpisode / RearmProbe / StartCooldown / Wait / Retry / Exhaust / GiveUp`), with
  exponential backoff + jitter + `Retry-After` parsing in
  [`recovery_policy/timing.py`](../../../src/free_claude_code/providers/recovery_policy/timing.py).

## Layer 2 — Failure classification (what kind of failure is it?)

[`failure_classification/classifier.py`](../../../src/free_claude_code/providers/failure_classification/classifier.py)
`classify(exc) → FailureVerdict`, merging evidence from `ExecutionFailure.kind`,
OpenAI SDK errors, HTTP status, and transport errors. Providers may pre-empt generic
classification with `ProviderFailureOverride` hooks
([canonical_failures.py](../../../src/free_claude_code/providers/canonical_failures.py))
— e.g. NIM's bespoke "context window exhaustion" and "degraded function" bodies
([nvidia_nim/client.py](../../../src/free_claude_code/providers/nvidia_nim/client.py)).

Verdicts drive three separate budgets:

| Budget | Decides | Code |
| --- | --- | --- |
| Retry attempts (backoff) | is a transient retry worth it? | `ProviderExecution` attempt budget, `RecoveryTiming` |
| Request corrections | can the request itself be fixed deterministically? | `request_correction/corrector.py` — correction lessons (reasoning params, tool schemas, NIM chat-template fields) may consume at most one extra attempt (`ProviderCorrectionAction.RETRY/FINAL`) |
| Key/provider fallback | should a *different* credential or model serve it? | model fallback (layer 4) + `api_key_number` on every `ProviderModelTarget` |

## Layer 3 — Stream-failure triage (mid-stream, nothing re-sent blindly)

[`stream_failure_resolution/decision.py`](../../../src/free_claude_code/providers/stream_failure_resolution/decision.py):
given the stage, whether a normal stop was seen, and whether content was released,
pure functions decide `is_hidden_stop()`, legal `repairs()`, `can_restart()`, and
`next_step()`. Close-time errors never override an established outcome
([providers/http.py `close_provider_stream`](../../../src/free_claude_code/providers/http.py)).

## Layer 4 — Model fallback with mid-stream continuation

[`application/model_fallback/`](../../../src/free_claude_code/application/model_fallback/):
`next_step()` (pure) → `Fail | Handoff | Fallback(seed)`. The remarkable case is
**Fallback with a `ContinuationSeed`**: if the client already received frames, the
next provider replays the delivered prefix (deduplicated via
`core/continuation_overlap.py`, bounded by `core/delivered_response.py` evidence) and
continues — one client-visible response, no duplicate text, tool calls addressed by
`CompletedCall` evidence. Harness-retained history makes this precise
(`core/history_replay.py`). Details: [application-layer.md](application-layer.md).

Fallbacks are configured per deployment (`settings.model_fallbacks`: ordered models,
each with its own reasoning preference and API-key number), so a failed request may
consume usage from more than one provider before succeeding — a documented trade-off,
not a bug.

## Layer 5 — Retry-able infrastructure details

- Token counting never blocks requests: estimation readiness is awaited per lease
  (`wait_for_token_estimation`), with an offline tiktable fallback
  ([core/token_estimation.py](../../../src/free_claude_code/core/token_estimation.py)).
- Outbound chat deliveries are queued and serialized per platform with delivery-failure
  handling ([messaging/limiter.py](../../../src/free_claude_code/messaging/limiter.py),
  `delivery_failures/`).
- Config applies are persisted before restart and swap generations atomically — a
  crash during apply never loses the previous working config.
- Resource cleanup is outcome-preserving everywhere (streams, responses, tasks,
  database) — see `providers/http.py`, `core/async_tasks.py`,
  `runtime/lifecycle.py`.

## What FCC does *not* do

- No request queuing across restarts: in-flight generations die on process restart
  (messaging sessions re-queue at the chat-platform level).
- No semantic caching or response deduplication across requests.
- No per-user quotas (single-user local deployment assumption; proxy auth is a single
  shared token).

## Design lessons for a rewrite (see also [design-lessons.md](design-lessons.md))

1. **Order matters**: cheap local admission (window+bulkhead) → classification →
   correction → fallback. Each layer can only escalate to the next; no layer retries
   what a lower layer already rejected.
2. **Separate the three retry budgets** (attempts, corrections, fallbacks) — mixing
   them is how proxies hammer dead providers.
3. **Mid-stream failover is a feature worth building**; it requires delivered-output
   evidence and completion evidence as first-class data, which then benefits
   diagnostics too.
4. **Pure decision functions + async interpreters** keep all of this testable without
   a single mock HTTP server.
