# Runtime, Config, CLI & Persistence (`runtime/`, `config/`, `cli/`)

## `runtime/` — the owning layer (31 files / ~7.5k lines)

Everything here is about **ownership and lifecycle**: who starts, who stops, in what
order, and who owns state.

### Composition root: `bootstrap.py`

[`runtime/bootstrap.py`](../../../src/free_claude_code/runtime/bootstrap.py) —
`build_asgi_app(settings, restart_callback)` is the *single* place the production
object graph is wired: logging, `OpenAIAuthManager` + `CopilotAuthManager` (injected as
lazy provider-loader partials), `ProviderRuntimeManager`, `SQLiteDatabase`,
`CodeService`, `ApplicationRuntime`, then `ApiServices(...)` → `RuntimeASGIApp`
([`asgi.py`](../../../src/free_claude_code/runtime/asgi.py) — ASGI lifespan adapter:
`start()`/`close()` bound to server lifespan) → `create_app(services)`.
The transcriber is built lazily via `transcriber_factory` (NIM Riva or local Whisper)
only when voice notes are enabled.

### `ApplicationRuntime` — single owner for startup/shutdown

[`runtime/application.py`](../../../src/free_claude_code/runtime/application.py):

- `start()` boots in ordered stages: provider manager → model catalog → messaging
  service (if configured) → readiness signals; `http_started()` / `begin_shutdown()` /
  `close()` with `best_effort` cleanup reporting
  ([`lifecycle.py`](../../../src/free_claude_code/runtime/lifecycle.py)).
- `apply_admin_config()` — the Admin UI "Apply" pipeline: validate → commit through
  `ConfigurationService` ([`configuration.py`](../../../src/free_claude_code/runtime/configuration.py),
  worker boundary so blocking config I/O never blocks the event loop) → **signal a
  restart**: `_signal_restart()` triggers the `restart_callback`, and the server process
  re-execs with new settings (`_restart_metadata`). Config changes are crash-safe
  because they're persisted before restart.
- Admin operations: `admin_config` / `admin_values` / `admin_status`,
  `test_provider`, `refresh_models`, connected-account login/cancel/disconnect,
  `stop_all` (cancel running work), folder picking (native dialog or browser).

### Provider generations: `ProviderRuntimeManager`

[`runtime/provider_manager.py`](../../../src/free_claude_code/runtime/provider_manager.py)
(861 L) — "Single-owner provider generations and progressively available model
metadata":

- Each config apply creates a new **`_ProviderGeneration`** (monotonic
  `generation_id`); requests acquire a `ProviderGenerationLease` that pins the
  generation's settings snapshot and exposes `resolve_provider()`,
  `wait_for_token_estimation()`, `model_info()`, and `release()` (async context
  manager). Old generations clean up when their leases drain — in-flight requests keep
  their old provider instances while new requests use new settings.
- `ModelCatalogPublisher.publish()` progressively publishes model metadata so the
  picker can populate before all providers finish discovery.

### SQLite persistence

- [`runtime/sqlite_database.py`](../../../src/free_claude_code/runtime/sqlite_database.py)
  — owns the connection pool; "the application holds the owner lock until both
  features close"; each transaction exclusively leases one connection.
- `code_sessions_sqlite.py` + `messaging_sqlite.py` — feature-specific stores.
- [`runtime/sqlite_migrations/`](../../../src/free_claude_code/runtime/sqlite_migrations/)
  — numbered migration modules `v0001`–`v0005` (code schema, code permissions, context
  usage, messaging schema, active code prompts) with a legacy-database import path
  (`legacy_code_database_path`).
- `codex_app_server.py` / `codex_protocol.py` / `codex_catalog.py` — Codex app-server
  protocol implementation used by browser Code sessions.

## `config/` — pure, validated settings (27 files / ~5.3k lines)

- [`settings.py`](../../../src/free_claude_code/config/settings.py) (880 L) —
  `Settings(BaseModel)` with `frozen=True, validate_default=True` and **no file or
  process I/O** — a pure schema of ~172 fields: provider key lists, model refs, tier
  models (`MODEL_FABLE`…), fallbacks, reasoning preference, rate limit/concurrency,
  proxy, logging, messaging, voice. Construction from env happens elsewhere.
- [`loader.py`](../../../src/free_claude_code/config/loader.py) —
  `ManagedConfigStore`: "canonical managed-config loading, precedence, provenance, and
  caching" — merges `~/.fcc/.env` (see
  [`paths.py`](../../../src/free_claude_code/config/paths.py), `FCC_CONFIG_DIRNAME`),
  process env, and Admin-UI-applied values with provenance tracking.
- [`provider_catalog.py`](../../../src/free_claude_code/config/provider_catalog.py)
  (843 L) — the neutral provider catalog (see [providers.md](providers.md)).
- [`api_keys.py`](../../../src/free_claude_code/config/api_keys.py) — `ApiKeyList`
  semantics: ordered numbered keys (`selected_api_key(keys, n)`), comma-separated
  encode/decode, `SecretStr` wrapping.
- [`model_refs.py`](../../../src/free_claude_code/config/model_refs.py) — parsing of
  `provider/model` refs (`parse_provider_type`, `parse_model_name`).
- [`custom_providers.py`](../../../src/free_claude_code/config/custom_providers.py) —
  user-defined endpoint models (base URL, keys, API format, model IDs).
- [`env_migrations.py`](../../../src/free_claude_code/config/env_migrations.py) (505 L)
  — one-time consolidation of legacy dotenv state (renames, merges).
- [`reasoning.py`](../../../src/free_claude_code/config/reasoning.py) —
  `ReasoningPreference` (user-configurable: Off/From client/Low…Max/Inherit) —
  distinct from `core.reasoning.ReasoningPolicy` (the resolved, provider-facing form).
- `logging_config.py`, `server_urls.py`, `env_files.py`, `admin/` (admin UI value
  validation), `constants.py`.

## `cli/` — entrypoints and process management (38 files / ~4.1k lines)

- [`entrypoints.py`](../../../src/free_claude_code/cli/entrypoints.py) — tiny: maps
  `fcc-server` → `serve`, `fcc-doctor` → `doctor` (defined in
  [`pyproject.toml`](../../../pyproject.toml) `[project.scripts]`).
- `uvicorn_server.py` / `server_socket.py` — uvicorn hosting with restart support
  (re-exec on config apply).
- [`launchers/`](../../../src/free_claude_code/cli/launchers/) — one module per agent
  (`claude.py`, `codex.py`, `pi.py`, `opencode.py`, `cline.py`, `hermes.py`, `dsh.py`,
  `grok.py`, `muse.py`, `agy.py`, `aider.py`) + `common.py` / `runner.py`:
  ensure the server is running, then spawn the agent configured to talk to FCC
  (env-var rewriting via `harnesses/`). `_config.py` siblings hold per-agent config
  editing.
- `doctor.py` — environment diagnostics for bug reports.
- `desktop.py` / `desktop_entrypoint.py` / `desktop_tray.py` / `macos_app.py` /
  `desktop_assets.py` — desktop launcher (tray/menu-bar icon via pystray, bundled
  macOS app build; `scripts/build_macos_launcher.py`).
- `process_registry.py` — tracking spawned agent processes; `local_http.py` — local
  HTTP helpers; `clipboard.py` — pyperclip wrapper.

## Design lessons for a rewrite (see also [design-lessons.md](design-lessons.md))

1. **Single composition root.** All wiring in `bootstrap.py`; every other module takes
   its dependencies as constructor arguments. Makes the graph greppable and testable.
2. **Generational config swaps.** A monotonic generation id + per-request leases let
   config changes apply atomically without dropping in-flight requests or leaking old
   provider instances — most proxies restart the world instead.
3. **Frozen, I/O-free settings schema.** `Settings` is a pure value; all I/O lives in
   the loader. Env → schema mapping is testable without touching the filesystem.
4. **Numbered key lists with explicit selection** (`api_key_number` travels through
   routing, admission, and provider caching as part of the key) enable per-key
   rotation and fallback instead of a single global key.
5. **Migrations as plain numbered modules** over a single owner-locked SQLite pool.
