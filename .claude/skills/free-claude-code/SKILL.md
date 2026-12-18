---
name: free-claude-code
description: Preserved architecture reference for Free Claude Code (FCC), the local proxy connecting coding agents to AI providers. The FCC source tree was removed from this workspace; these docs are kept as design reference. Use when designing or extending the nim-claude proxy and wanting FCC's proven mechanisms (dialect translation, provider admission, mid-stream failover) as reference.
---

# Free Claude Code — Architecture Reference

> **Note:** the FCC source tree is no longer checked out in this workspace — it was
> studied during nim-claude's design and then removed. These documents are the
> preserved analysis; file paths below refer to the upstream repository
> ([Alishahryar1/free-claude-code](https://github.com/Alishahryar1/free-claude-code)),
> not to local files.

FCC is a local FastAPI proxy: coding agents talk vendor APIs to `127.0.0.1:8082`; FCC
translates four wire dialects (Anthropic Messages, OpenAI Chat Completions, OpenAI
Responses, Gemini) and routes to ~60 providers with retry, rate limiting, fallback,
and mid-stream provider failover. Python 3.14 / uv / FastAPI / pytest; ~465 files,
~81k lines under `src/free_claude_code/`.

## Quick orientation (60 seconds)

1. Requests enter through **`api/`** (FastAPI), get routed by **`application/`**
   (`ModelRouter` → `ProviderExecutor`), execute against **`providers/`**
   (`BaseProvider` implementations behind an admission controller), and stream back as
   **`StreamOutput`** packets defined in **`core/`**.
2. Everything is wired once in **`runtime/bootstrap.py`**; config is a frozen
   **`config/Settings`** pinned per request via generation leases.
3. Failures are one type (`ExecutionFailure` + `FailureKind`); recovery decisions are
   pure functions over delivered-output evidence.

## Docs

| Doc | Contents |
| --- | --- |
| [overview.md](overview.md) | What FCC is, package map, stack, entry points, reading order |
| [architecture.md](architecture.md) | Layers, DI/composition root, life-of-a-request diagram, state ownership, concurrency model |
| [core-protocols.md](core-protocols.md) | `StreamOutput`, `CompletedCall`, failure semantics, the 4 dialect packages, replay/continuation, core utilities |
| [application-layer.md](application-layer.md) | `ProviderExecutor`, `ModelRouter`, fallback engine (`next_step`), reasoning resolution |
| [providers.md](providers.md) | Provider contract, ownership/behavior split, catalog+factory, admission control, request correction, provider quirks |
| [reliability.md](reliability.md) | The full resilience stack: admission → classification → correction → fallback → continuation |
| [api-layer.md](api-layer.md) | App factory, routes, handlers, stream egress, auth, Admin API |
| [runtime-cli.md](runtime-cli.md) | Bootstrap, `ApplicationRuntime`, provider generations, SQLite, `config/`, CLI + launchers |
| [harnesses.md](harnesses.md) | 12 coding-agent integrations (config rewriting) + Discord/Telegram messaging |
| [testing.md](testing.md) | Unit/e2e/smoke suites, pytest markers, CI gates, release tooling |
| [design-lessons.md](design-lessons.md) | ⭐ Patterns to copy, weak points, improvement ideas for new development |

## Working in this codebase

- Run/tests: `uv run pytest -v --tb=short` (single test:
  `uv run pytest path::test_name -v`); full CI: `./scripts/ci.sh`; types:
  `uv run pyrefly check`; format/lint: `uv run ruff format` / `uv run ruff check --fix`.
- Python 3.14: no `from __future__ import annotations`; suppression comments
  (`# type: ignore` etc.) are banned in CI — fix the typing instead.
- Shared Anthropic protocol behavior stays in `core/anthropic/`; provider-specific
  config stays in the provider that owns it; the provider catalog must not import
  provider implementations (contract-tested).
- PRs touching `src/`, `scripts/`, `assets/`, `pyproject.toml`, `uv.lock` need
  `patch:/minor:/major:` title prefixes; version numbers are computed post-merge.
