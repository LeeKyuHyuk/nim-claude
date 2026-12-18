# API Layer (`src/free_claude_code/api/`)

> 31 files / ~5k lines. FastAPI adapter: four generation dialects + Admin UI + Code
> sessions, with middleware for correlation, lifetimes, and per-dialect error
> serialization.

## App factory & middleware

[`api/app.py`](../../../src/free_claude_code/api/app.py) — `create_app(services: ApiServices)`
is a **pure factory**: the app receives every runtime capability as an explicit
`ApiServices` dataclass ([`api/ports.py`](../../../src/free_claude_code/api/ports.py)):

```python
@dataclass
class ApiServices:
    requests: RequestRuntimePort   # acquire() → RequestRuntimeLease (settings, generation_id, model_info…)
    admin: AdminRuntimePort        # config apply/restart, transcriber, connected accounts
    tasks: TaskController          # background task ownership
    web_tools: WebToolsPort        # web search/fetch
    integrations: AdminIntegrationsPort
    code: CodeApplicationPort      # browser Code sessions
```

Middleware stack (added in reverse order of execution):
`RequestCorrelationMiddleware` (request IDs, `attach_request_id_headers`),
`RequestOutcomeMiddleware` (per-request outcome diagnostics), `ClientRequestLifetimeMiddleware`
([`request_lifetime.py`](../../../src/free_claude_code/api/request_lifetime.py) — client-owned
lifetime boundary: for `/v1/messages`, `/v1/responses`, `count_tokens`,
`code/folder-picker` the *client* connection governs lifetime; server-side release is
bound to response completion via `bind_response_lifetime(response, lease.release)`),
and `AdminNoStoreMiddleware` (no-cache for Admin pages).

Exception handlers serialize by **dialect of the request path** (`generation_api(path)`
→ `"messages" | "chat" | "responses" | "gemini"`): HTTPException → OpenAI error payload
for `chat`, Gemini payload for `gemini`; `RequestValidationError` → 400 with
dialect-shaped payloads plus a redacted body-shape log (`validation_log.py`);
`ApplicationError` → `ordinary_application_error_response(...)` in the right wire
format; everything else → 500 with credential-safe messages
(`core/diagnostics.safe_exception_message`), traceback logging opt-in via
`settings.log_api_error_tracebacks`.

## Generation routes

[`api/routes.py`](../../../src/free_claude_code/api/routes.py):

| Route | Handler |
| --- | --- |
| `POST /v1/messages` | Anthropic Messages (JSON or SSE with `stream: true`) — `probe_messages` answers `HEAD/OPTIONS` with 204 + `Allow` |
| `POST /v1/responses` | OpenAI Responses (always streams) |
| `POST /v1/chat/completions` | OpenAI Chat Completions |
| `POST /v1beta/models/{resource:path}` + `POST /v1/models/{...}` | Gemini `generateContent` / `streamGenerateContent` |
| `POST /v1/messages/count_tokens` | Anthropic token counting |
| `GET /v1/models` (+ `?view=messages` / `view=muse` variants) | model list in OpenAI shape (`api/model_catalog.py` builds views) |
| `GET /`, `/health` | root info, health |

The typical flow (`_create_messages_response`, routes.py:170):

1. `lease = await services.requests.acquire()` — a `RequestRuntimeLease` pins the
   settings snapshot, generation id, model-info lookup, and token-estimation readiness.
2. `ModelRouter(lease.settings).resolve(model)` → route; `supports_native_messages()`
   decides **passthrough** (`NativeMessagesRequest(raw)` — raw dict forwarded) vs
   **modeled** (`MessagesRequest.model_validate(raw)`, with
   `reject_inline_system_turns` for clients that smuggle system turns).
3. Construct the dialect handler (`MessagesHandler`, `ResponsesHandler`, `ChatHandler`,
   `GeminiHandler` in [`api/handlers/`](../../../src/free_claude_code/api/handlers/))
   with the lease's dependencies and call `handler.create(...)`.
4. Error paths release the lease explicitly (`ApplicationError` → dialect-shaped error;
   `BaseException` → release + re-raise); success binds release to response lifetime.

`/v1/messages` route bodies are intentionally accepted as raw dicts (`Body()`) so the
passthrough path never round-trips through Pydantic and can't drop unknown fields.

## Dialect handlers (`api/handlers/`)

`messages.py` (`MessagesHandler`), `responses.py`, `chat.py`, `gemini.py`,
`token_count.py`, `classifier_response.py` (projection of thinking-classifier output).
Handlers own **request preparation + response shaping** for one dialect and delegate
execution to `ProviderExecutor` (see [application-layer.md](application-layer.md)).

## Stream egress plumbing

- [`api/stream_publication.py`](../../../src/free_claude_code/api/stream_publication.py)
  — `PacketPublication`: "Project response frames and track their publication as one
  packet." Stages + commits state together per `StreamOutput` packet; keeps a
  `DeliveredResponse` (core) as delivered evidence; applies `ClassifierProjection`
  when `hide_reasoning` is on (strips/rewrites reasoning frames per wire dialect).
- [`api/response_streams.py`](../../../src/free_claude_code/api/response_streams.py)
  — FastAPI `StreamingResponse` wrappers per wire format (Anthropic SSE headers,
  terminal error/failure frames from core, `text/event-stream` for OpenAI, JSON for
  Gemini non-stream).
- [`api/stream_delivery.py`](../../../src/free_claude_code/api/stream_delivery.py)
  — bridges the wire-agnostic `StreamDeliveryState` (core) into per-request context
  (`current_stream_delivery`) so the executor/fallback layers can consult what was
  delivered.
- [`api/stream_frames.py`](../../../src/free_claude_code/api/stream_frames.py) —
  frame-shape helpers shared by handlers.

## Auth

[`api/dependencies.py`](../../../src/free_claude_code/api/dependencies.py) — optional
**Proxy Authentication**: `require_proxy_auth` / `require_anthropic_proxy_auth` /
`require_gemini_proxy_auth` compare the request's bearer token against the configured
proxy token (`_proxy_token_matches`, constant-time compare). Disabled when no token is
configured. `resolve_provider` exposes the provider resolver to handlers via DI.

## Admin surface

- [`api/admin_routes.py`](../../../src/free_claude_code/api/admin_routes.py) (613 L) —
  `/admin` SPA (static assets in [`api/admin_static/`](../../../src/free_claude_code/api/admin_static/),
  versioned at `/admin/assets/{version}/...`) and its JSON API:
  `GET/POST /admin/api/config[/apply]`, `/admin/api/status`,
  per-provider `test` / `local-status` / OAuth `auth` + `login` + `cancel` + `DELETE`,
  `/admin/api/models`, and integration connect/disconnect endpoints (claude-vscode,
  vscode-chat, claude-desktop, dsh-desktop, jetbrains-acp, claude-onboarding).
  [`api/admin_security.py`](../../../src/free_claude_code/api/admin_security.py) +
  [`admin_cache.py`](../../../src/free_claude_code/api/admin_cache.py) handle admin
  auth and no-store headers.
- [`api/code_sessions_routes.py`](../../../src/free_claude_code/api/code_sessions_routes.py)
  — browser Code-session CRUD/steering over `services.code` (SQLite-backed,
  see [runtime-cli.md](runtime-cli.md)).
- [`api/detection.py`](../../../src/free_claude_code/api/detection.py) — client-type
  detection (Claude Code vs Codex vs Muse…) used to adapt responses.
- [`api/request_ids.py`](../../../src/free_claude_code/api/request_ids.py) /
  [`request_outcomes.py`](../../../src/free_claude_code/api/request_outcomes.py) /
  [`request_errors.py`](../../../src/free_claude_code/api/request_errors.py) /
  [`inline_system_turns.py`](../../../src/free_claude_code/api/inline_system_turns.py) /
  [`markdown.py`](../../../src/free_claude_code/api/markdown.py) /
  [`classifier_projection.py`](../../../src/free_claude_code/api/classifier_projection.py)
  — focused single-purpose modules (correlation, diagnostics, error mapping, request
  hygiene, HTML rendering, reasoning-hiding projection).

## Design lessons for a rewrite (see also [design-lessons.md](design-lessons.md))

1. **Pure app factory + explicit service ports.** `ApiServices` makes the HTTP layer a
   thin adapter; tests construct real services without monkey-patching globals.
2. **Per-request lease object.** Settings snapshot, generation id, readiness waits, and
   release travel together — no ambient config reads mid-request, and cleanup is
   guaranteed on both success and error paths.
3. **Serialize errors where the dialect is known** (path-based), from a single
   protocol-neutral failure type.
4. **Passthrough before modeling.** When the upstream speaks the same dialect, forward
   the raw body — modeled round-trips silently drop fields and break signatures.
