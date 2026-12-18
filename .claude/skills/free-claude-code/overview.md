# Free Claude Code — Overview

Free Claude Code (FCC) is a local proxy server that connects any coding agent
("harness") to ~60 AI providers. A coding agent is configured to talk to
`http://127.0.0.1:8082` as if it were the vendor API; FCC translates the wire protocol,
routes to the configured provider/model, and keeps working through provider failures.

- **License**: AGPL-3.0-only. Upstream: `Alishahryar1/free-claude-code`.
- **Python**: pinned 3.14.10, managed by uv. Package: `free_claude_code` under `src/`.
- **Server**: FastAPI + uvicorn; SQLite persistence; local Admin UI SPA.

## What it does, end to end

1. `fcc-server` starts the proxy + Admin UI (config in `~/.fcc/.env`).
2. The user configures a provider key + model in the Admin UI (`/admin`).
3. `fcc-claude` (or `fcc-codex`, …) launches the coding agent with proxy env vars
   pointing at FCC.
4. Agent requests hit `/v1/messages` (Anthropic), `/v1/responses`,
   `/v1/chat/completions`, or Gemini `generateContent` — **all four dialects are
   served by the same process**, routed to the selected provider.
5. FCC translates protocols, streams SSE back in the agent's dialect, retries,
   rate-limits, falls back across models/providers/keys, and can even switch
   providers **mid-stream** when one dies.

## Package map (src/free_claude_code/, 465 files / ~81k lines)

| Package | Size | Role | Doc |
| --- | --- | --- | --- |
| `core/` | 100 f / 19k | Protocol translation, SSE mechanics, StreamOutput, failure semantics | [core-protocols.md](core-protocols.md) |
| `providers/` | 137 f / 23k | Upstream clients, per-provider quirks, admission control, recovery | [providers.md](providers.md) |
| `application/` | 26 f / 5.7k | Routing, execution, fallback engine, reasoning, code sessions | [application-layer.md](application-layer.md) |
| `api/` | 31 f / 5k | FastAPI routes, 4 dialect endpoints, Admin UI, stream egress | [api-layer.md](api-layer.md) |
| `runtime/` | 31 f / 7.5k | Composition root, lifecycle, provider generations, SQLite | [runtime-cli.md](runtime-cli.md) |
| `config/` | 27 f / 5.3k | Frozen Settings schema, loader, provider catalog, keys | [runtime-cli.md](runtime-cli.md) |
| `cli/` | 38 f / 4.1k | Entry points, per-agent launchers, desktop app, doctor | [runtime-cli.md](runtime-cli.md) |
| `messaging/` | 54 f / 9k | Discord/Telegram bots, voice notes, command dispatch | [harnesses.md](harnesses.md) |
| `harnesses/` | 20 f / 2.6k | Config rewriting for 12 coding agents, integrations | [harnesses.md](harnesses.md) |

Tests: ~495 unit files + 22 Playwright e2e files + opt-in live smoke — see
[testing.md](testing.md).

## Tech stack

- **Web**: FastAPI, uvicorn, httpx (+ `httpx2`), Pydantic v2, anyio.
- **Providers**: openai SDK, google-auth, github-copilot-sdk, nvidia-riva-client.
- **Platforms**: discord.py, python-telegram-bot.
- **Storage**: SQLAlchemy (thin usage) over a plain SQLite file (`~/.fcc/`).
- **Observability**: loguru (structured `extra.trace_payload`), tiktoken (bundled
  `cl100k_base.tiktoken` for offline token estimation).
- **Tooling**: uv, ruff (format+lint), pyrefly (strict typing), pytest +
  pytest-xdist/asyncio/playwright/cov, hatchling + hatch-vcs (version from git).

## Entry points

| Command | Code |
| --- | --- |
| `fcc-server` | `cli/entrypoints.py:serve` → `runtime/bootstrap.build_asgi_app` |
| `fcc-doctor` | `cli/entrypoints.py:doctor` → `cli/doctor.py` |
| `fcc-claude` … `fcc-aider` (11 launchers) | `cli/launchers/<agent>.py:launch` |
| `fcc-desktop` (GUI) | `cli/desktop_entrypoint.py:launch` |
| `fcc-update` | `scripts/update/fcc-update` (installed via wheel shared-scripts) |

## Reading order for a newcomer

1. [architecture.md](architecture.md) — layers and the life of a request.
2. [core-protocols.md](core-protocols.md) — StreamOutput + failure model (the vocabulary
   everything else uses).
3. [providers.md](providers.md) — provider contract + admission control.
4. [application-layer.md](application-layer.md) — routing/fallback execution.
5. [design-lessons.md](design-lessons.md) — what to copy, what to improve.
