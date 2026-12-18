# Testing & CI

## Test suites

| Suite | Location | Count | Nature |
| --- | --- | --- | --- |
| Unit/contract | [`tests/`](../../../tests/) | ~495 files | Fast, hermetic; mirrors the src package tree (`tests/core/`, `tests/providers/`, `tests/api/`, `tests/application/`, `tests/runtime/`, `tests/cli/`, `tests/messaging/`, `tests/harnesses/`, `tests/config/`, `tests/contracts/`, `tests/scripts/`) |
| E2E (browser) | [`e2e/`](../../../e2e/) | 22 files | Playwright (chromium) against the real server + Admin SPA: admin apply/models/providers, integrations (VS Code, JetBrains ACP, Claude/Codex desktop, Antigravity), code sessions, messaging storage recovery, progressive startup |
| Smoke (live) | [`smoke/`](../../../smoke/) | opt-in | Touch real services; gated by markers + `FCC_SMOKE_TARGETS`; `smoke/prereq/` (live provider/messaging/CLI/voice prereqs), `smoke/desktop/` (macOS launcher), `smoke/installers/`, `smoke/product/` |

## pytest configuration ([pyproject.toml](../../../pyproject.toml))

- `pythonpath = ["src", "."]`; `testpaths = ["tests"]` (e2e/smoke run explicitly).
- `addopts = "-p e2e.thread_diagnostics -n auto --dist=worksteal"` — **xdist parallel
  by default** with worksteal scheduling; the `e2e.thread_diagnostics` plugin (in
  `e2e/thread_diagnostics.py`) instruments every run.
- `tmp_path_retention_policy = "failed"`; warnings are errors (`filterwarnings =
  ["error"]`) with a single Starlette exemption.
- Markers: `live`, `interactive`, `provider`, `messaging`, `cli`, `clients`, `voice`,
  `contract` (deterministic feature contracts), `smoke_target(name)` (routes smoke
  tests behind `FCC_SMOKE_TARGETS`), `xdist_group(name)` — provider smoke items group
  under `--dist=loadgroup` to avoid parallel hits against one provider.

Rich shared fixture/helper modules instead of heavy base classes:
`tests/mock_calls.py`, `provider_request_mocks.py`, `provider_calls.py`,
`stream_packets.py` / `stream_contracts.py` (SSE frame builders/validators),
`wire_payload.py` / `workflow_payload.py`, `fixture_types.py`, `assertions.py`,
`public_stream.py`, `code_sessions_support.py`, `web_tools_support.py`.

## Commands

```bash
uv run pytest -v --tb=short                        # unit tests (parallel by default)
uv run pytest tests/core/test_rate_limit.py -v     # one file
uv run pytest tests/core/test_rate_limit.py::test_name -v   # one test
uv run pytest -m contract -v                       # one marker
./scripts/ci.sh                                    # full CI: ruff format/check, pyrefly, pytest,
                                                   #   playwright install chromium + e2e,
                                                   #   (macOS) launcher build + desktop smoke
./scripts/ci.sh --only pytest --dry-run            # subset/preview flags
```

## Quality gates

- **Ruff**: format + check (`E,W,F,I,UP,B,C4,SIM,PERF,RUF`; E501 left to the
  formatter; isort with `known-first-party = ["free_claude_code", "smoke"]`).
- **Pyrefly** strict preset (Python 3.14): warnings fail; explicit-any, no-any-return,
  unknown-return/attribute types are errors; optional extras (torch/transformers/…)
  are in `ignore-missing-imports`. CI bans `# type: ignore` and friends.
- **Contract tests** (`tests/contracts/`, `contract` marker) pin architectural rules —
  e.g. the provider catalog staying import-free of provider implementations
  (see [providers.md](providers.md)).

## Release tooling (`scripts/`)

`publish_release.py` + `validate_release.py` + `check_version_policy.py` — version is
computed post-merge from VCS (hatch-vcs), tag created by publishing; PR titles on
`src/`/`scripts/`/`assets/`/`pyproject.toml`/`uv.lock` must use
`patch:/minor:/major:` prefixes (enforced by `check_version_policy.py`).
`ci_shards.py` / `ci_timings.py` split CI across shards; install/uninstall/update
scripts per OS (`install.sh`, `install.ps1`, `update/fcc-update`).

## Design lessons for a rewrite (see also [design-lessons.md](design-lessons.md))

1. **Mirror src layout in tests** and keep per-area support modules — at 500+ test
   files the fixture economy matters more than any single test.
2. **Pin architecture with contract tests**, not review: import-boundary rules and
   wire-format compatibility live in CI, not in docs.
3. **Parallel-by-default pytest with explicit grouping** for anything touching shared
   external resources (`xdist_group`).
4. **Warnings-as-errors** keeps dependency upgrades honest.
