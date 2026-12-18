# Design Lessons — Building Something Better

This is the synthesis file for **new development using FCC as reference architecture**:
patterns worth copying verbatim, traps it fell into, and concrete improvement ideas.

## Patterns worth copying (with evidence)

1. **One internal lingua franca + one evidence type.** Anthropic Messages as the
   canonical internal model and `CompletedCall`/`StreamOutput`
   ([core/stream_output.py](../../../src/free_claude_code/core/stream_output.py)) as the
   universal stream packet. N dialects × M providers composes without N×M converters:
   each dialect translates to/from the canonical form, each provider emits canonical
   packets. *Copy this before anything else.*
2. **Ownership/behavior split for provider families.** `OpenAIChatProvider` (HTTP +
   discovery) vs `OpenAIChatBehavior` (quirks) vs declarative `OpenAIChatProfile`s
   ([providers.md](providers.md)). 60 providers, one transport, per-provider diffs as
   data.
3. **Pure decision functions, async interpreters.** Retry policy
   (`recovery_policy/decision.py`), stream-failover (`model_fallback/decision.py`),
   stream-repair (`stream_failure_resolution/decision.py`) are all side-effect-free
   functions from evidence to declarative steps. The async shells are trivial.
4. **Generational state swaps.** Config applies create a new generation; requests hold
   leases on the old one until they drain
   ([runtime/provider_manager.py](../../../src/free_claude_code/runtime/provider_manager.py)).
   Atomic updates with zero dropped requests.
5. **Per-request leases with pinned settings.** No ambient config reads; cleanup
   bound to response lifetime ([api/routes.py](../../../src/free_claude_code/api/routes.py)).
6. **Composition root + Protocol ports** (`application/ports.py`, `api/ports.py`),
   enforced by contract tests (catalog must not import provider implementations).
7. **Frozen dataclasses everywhere state is shared**: `ProviderConfig`,
   `ReasoningPolicy`, `ExecutionFailure`, `StreamOutput`, decisions/transitions.
8. **Delivered-output evidence as data** (`DeliveredResponse`, `StreamDeliveryState`)
   — enables mid-stream failover, accurate diagnostics, and bounded memory.
9. **Client-credential hygiene**: `ProviderCall.request_headers` is repr-excluded;
   diagnostics redact by default (`core/diagnostics.py`); raw payload logging is
   opt-in per flag.
10. **Reversible integrations**: harness config rewriting described as data, applied
    per-process, undone on disconnect ([harnesses.md](harnesses.md)).
11. **Warnings-as-errors + strict typing + banned suppression comments** — the codebase
    has almost no `type: ignore` debt (see [testing.md](testing.md)).

## Weak points & improvement ideas

| FCC approach | Limitation | Improvement for a new system |
| --- | --- | --- |
| Frames are pre-serialized SSE strings | Dialect-specific re-parsing at the edges (`call_references` decodes 4 formats from strings); packet mutation means re-serializing | Keep an internal typed event IR; serialize once at egress. Keep string frames only as a cache of the serialization |
| Anthropic Messages as canonical model | Bias toward Claude-shaped semantics; Responses/Gemini features that don't map cleanly get lossy treatment | Canonical *internal IR* independent of any vendor; dialect packages become pure views |
| Single SQLite file, owner-locked | One writer; migration coupling between features | Consider per-feature stores or WAL + explicit single-writer queue |
| Per-credential admission in-process | Limits don't coordinate across multiple FCC instances or restarts (windows reset) | Optional shared limiter backend (file/db) for multi-process setups |
| Recovery episodes keyed by model string | A provider-wide outage opens N episodes (one per model) | Add a provider-level episode that model episodes subscribe to |
| Restart-on-config-apply (re-exec) | Brief downtime; in-flight requests die | True hot-reload is possible given generational settings — the re-exec is mostly for env-level changes; restrict it to those |
| Large single files at the seams | `admission.py` 1155 L, `history_replay.py` 1336 L, `conversion.py` ~900 L — coherent but heavy | Split by state machine phase; FCC already shows the seams (pure decision modules extracted from them) |
| Gemini dialect is thinnest | Some Gemini-only features (cached content, function-calling modes) have no path | If Gemini is a target, design its dialect package first-class from the start |
| No request queue across restarts | In-flight work lost on restart | Persist intent (queue) for messaging/code sessions; generation requests are arguably fine to drop |
| Single-user assumption | One shared proxy token; no multi-tenant quotas | If needed, add identity + per-identity admission (the admission controller already parameterizes per credential) |

## Extension points FCC already exposes (useful to mirror)

- `ProviderFactory` loaders injected at bootstrap (`runtime/bootstrap.py`) — add
  OAuth-backed providers without touching the factory.
- `ProviderFailureOverride` — per-provider error mapping hooks.
- `custom.py` providers — user-defined endpoints reusing existing wire transports.
- `ModelCatalogPublisher` protocol — publish model metadata from any source.
- Middleware stack + `ApiServices` — insert capabilities without touching handlers.

## Suggested reading order when porting a mechanism

1. `core/stream_output.py` + `core/stream_recovery.py` (evidence types)
2. `providers/base.py` + `providers/runtime/runtime.py` (contract + cache)
3. `application/model_fallback/decision.py` + `runner.py` (failover)
4. `providers/admission.py` + `recovery_policy/` (coordinated retries)
5. `runtime/bootstrap.py` + `runtime/provider_manager.py` (wiring + generations)

## Bottom line

FCC's differentiator is not any single feature but the **discipline that every
cross-cutting mechanism (retries, fallback, continuation, diagnostics) consumes the
same small set of immutable evidence types**. A new system that starts by defining
those types — stream packets, completion evidence, delivered evidence, canonical
failures — and builds pure decision functions over them will inherit most of FCC's
reliability without its compromises.
