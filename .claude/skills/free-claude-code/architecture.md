# Architecture

## Layering & dependency rules

```
┌──────────────────────────────────────────────────────────────┐
│ cli/          entry points, launchers, desktop               │
├──────────────────────────────────────────────────────────────┤
│ runtime/      composition root, lifecycle, generations, DB   │
├──────────────────────────────────────────────────────────────┤
│ api/          FastAPI: 4 dialects, Admin UI, stream egress   │
├──────────────────────────────────────────────────────────────┤
│ application/  routing, execution, fallback, reasoning        │
├───────────────────────────┬──────────────────────────────────┤
│ providers/                │ core/                            │
│ upstream clients,         │ protocol translation, SSE,       │
│ admission, recovery       │ StreamOutput, failures, replay   │
├───────────────────────────┴──────────────────────────────────┤
│ config/      frozen Settings + catalog (imported by all)     │
└──────────────────────────────────────────────────────────────┘
        harnesses/ (agent config rewriting) · messaging/ (chat bots)
        — consumers of the runtime, not part of the request path
```

Dependency direction is strictly downward; `core/` never imports upward, and
`config/provider_catalog.py` is contract-tested to stay free of provider
implementation imports. Cross-layer contracts are declared as Protocols next to their
consumers (`application/ports.py`, `api/ports.py`), not as shared base classes.

## Composition root & DI

Single wiring point: [`runtime/bootstrap.py`](../../../src/free_claude_code/runtime/bootstrap.py)
`build_asgi_app()` — auth managers, `ProviderRuntimeManager`, SQLite database,
`CodeService`, `ApplicationRuntime` → `ApiServices` (see
[api-layer.md](api-layer.md)) → `RuntimeASGIApp` → `create_app()`. No service locator,
no globals: every component receives dependencies via constructors, and request-scoped
state arrives as per-request value objects (`ProviderCall`, `RequestRuntimeLease`,
`RequestOutcome`).

## Life of a request (POST /v1/messages, stream: true)

```
Agent (Claude Code)                        FCC process
      │                                          │
      │  POST /v1/messages  (SSE requested)      │
      ├─────────────────────────────────────────▶│ 1. middleware: request-id, lifetime
      │                                          │ 2. acquire() → RequestRuntimeLease
      │                                          │    (settings snapshot, generation_id)
      │                                          │ 3. ModelRouter.resolve(model)
      │                                          │    → ResolvedModelRoute(primary, fallbacks)
      │                                          │ 4. passthrough? → NativeMessagesRequest(raw)
      │                                          │    else MessagesRequest.model_validate(raw)
      │                                          │ 5. MessagesHandler → ProviderExecutor
      │                                          │ 6. stream_model_candidates():
      │                                          │      open_candidate(0) →
      │                                          │        ProviderRuntimeManager.resolve_provider
      │                                          │        → provider.stream_messages(...)
      │                                          │          └ admission: sliding window +
      │                                          │            concurrency bulkhead + attempts
      │  ◀── SSE frames (StreamOutput packets) ──┤ 7. PacketPublication: project + record
      │                                          │    DeliveredResponse evidence
      │                                          │ 8. provider dies mid-stream?
      │                                          │    next_step(delivered, failure) →
      │                                          │    Fallback(ContinuationSeed) →
      │                                          │    candidate 1 replays prefix + continues
      │  ◀── seamless continuation ──────────────┤
      │  message_stop                            │ 9. bind_response_lifetime → lease.release
```

Key invariants:

- **Settings are pinned per request** by the lease; a config apply mid-request creates
  a new generation instead of mutating the old one (see
  [runtime-cli.md](runtime-cli.md)).
- **What the client has received is recorded** (`DeliveredResponse` +
  `StreamDeliveryState`) — every recovery decision consults this evidence, never
  private attempt history.
- **Failures are one type** (`ExecutionFailure` + `FailureKind`) from provider to wire;
  dialect serialization happens only at the HTTP edge (see
  [core-protocols.md](core-protocols.md)).

## The four dialect endpoints, one executor

All generation routes funnel into `ProviderExecutor` methods; each dialect differs
only in its `open_candidate` closure and response wrapper (see
[application-layer.md](application-layer.md)). Adding a wire dialect = one routes
entry + one handler + one executor method + one core dialect package.

## State ownership map

| State | Owner | Lifetime |
| --- | --- | --- |
| `Settings` snapshot | `RequestRuntimeLease` / generation | one request / one generation |
| Provider instances | `ProviderRuntime` cache | keyed (provider, key#), cleaned per generation drain |
| Recovery episodes, rate window | `ProviderAdmissionController` | per provider credential |
| Delivered output evidence | `DeliveredResponse` / `StreamDeliveryState` | one request |
| History-mode suggestions | `HistoryModeCache` | per session key, server lifetime |
| Code sessions, messaging | SQLite (`SQLiteDatabase` owner lock) | durable, migrated |
| Model catalog | `ProviderModelCache` + publisher | refreshed in background |

## Concurrency model

Single asyncio loop (uvicorn). Blocking work goes through
`core.async_tasks.run_sync_owned` (thread work that drains through caller
cancellation) or worker boundaries like `runtime/configuration.py`. Shared mutable
state uses `AsyncReadWriteLock` (writer-preferring) or generational snapshots rather
than fine-grained locks. Background tasks are owned (`TaskController`), never
fire-and-forget leaks — with the deliberate exception RUF006 allows where a task is
intentionally unawaited.

## Reliability in one picture

See [reliability.md](reliability.md) for the full story: sliding-window + bulkhead →
coordinated retry episodes (circuit breaker) → deterministic request correction →
model fallback with mid-stream continuation → key-level fallback → harness-level
integration.
