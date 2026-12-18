# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What This Workspace Is

**Root — nim-claude** (a Rust Cargo project, forked from the [claude-code-nim-template](https://github.com/leekyuhyuk/claude-code-nim-template)): a cross-platform desktop app that proxies Claude Code to the **NVIDIA NIM free hosted tier** (`https://integrate.api.nvidia.com/v1`) with 40 RPM enforcement, provider settings, and a monitoring GUI. Its `.claude/` configuration mechanically enforces the privacy and rate-limit rules below. See "nim-claude: Commands" and "nim-claude: Architecture" below.

nim-claude's architecture and integration mechanics were studied from the upstream [Free Claude Code](https://github.com/Alishahryar1/free-claude-code) (AGPL-3.0) project. That repository was used as a design reference only — nim-claude is an independent implementation — and the cloned source tree was removed after the design work; the preserved analysis lives in `.claude/skills/free-claude-code/`.

## Workspace Skill Rules (Mandatory)

The rules in `.claude/skills/` are mandatory for this workspace, not optional guidance. Read the relevant file before doing the corresponding work:

- **Commit Convention**: every commit message must follow [`.claude/skills/conventional-commits.md`](.claude/skills/conventional-commits.md) and be written in **English**.
- **Unit Tests**: all unit tests must follow [`.claude/skills/unit-test.md`](.claude/skills/unit-test.md).
- **Rust Code**: all Rust code must follow [`.claude/skills/rust/SKILL.md`](.claude/skills/rust/SKILL.md) (which links the binding style guide and coding-convention documents).

`.claude/skills/free-claude-code/` is different in kind: a **preserved architecture reference** for the upstream Free Claude Code project (whose source tree is not in this workspace), not a coding rule for this repo.

## nim-claude: Commands

All commands run from the repository root (the Cargo project):

```bash
cargo run                                          # run the app (proxy + GUI)
cargo build                                        # debug build
cargo test                                         # all unit tests
cargo test proxy::limiter                          # one module's tests
cargo test state::tests::record_usage_accumulates_tokens_and_time   # a single test
cargo fmt --all                                    # format (run before finishing)
cargo clippy --all-targets -- -D warnings          # lint; warnings fail
./scripts/ci.sh                                    # full local CI: fmt check, clippy, test, build
./scripts/build-all.sh                             # local release builds for all reachable targets → dist/ (cleans first, like make clean; --no-clean reuses the build cache)
```

No new dependencies without explicit user approval. The dependency set is deliberately small (axum, eframe/egui, tokio, reqwest with rustls, serde/serde_json, log); notably there is **no `futures-util`** — streaming is buffered, not incremental (see Architecture).

## nim-claude: Builds & Releases

- **Release profile** (`Cargo.toml`): `strip = true`, `lto = true`, `codegen-units = 1` — every `--release` build (local and CI) produces symbol-free optimized binaries intended for GitHub releases.
- **Release workflow** (`.github/workflows/release.yml`): on a `v*` tag (or manual dispatch) builds linux-x64/arm64 (musl targets via cargo-zigbuild → **fully static**, no glibc dependency), windows-x64/arm64 (MSVC), and macos arm64/x64 plus a universal binary (lipo), then attaches everything to a GitHub release.
- **Local builds** (`scripts/build-all.sh`): mirrors the workflow's target set with per-target precondition checks — missing toolchains are skipped with install instructions, and the script exits non-zero only if nothing built. It cleans first (`cargo clean` + `dist/` removed, like `make clean`) unless `--no-clean` is passed to reuse the build cache. Known local limitation on macOS: Homebrew's mingw-w64 ships no aarch64 toolchain, so windows-arm64 is CI-only. Output goes to `dist/` (gitignored).
- **GUI-only launch**: `src/main.rs` sets `#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`, so release builds open no console window next to the GUI on Windows (debug builds keep it for `cargo run` diagnostics). Every macOS artifact (arm64, x64, universal) additionally ships a drag-to-install `nim-claude.dmg` containing the `nim-claude.app` bundle (`Info.plist` lives in `packaging/macos/`; the release job renames assets per artifact, e.g. `nim-claude-macos-arm64.dmg`): `dmgbuild` (settings in `packaging/macos/dmgbuild-settings.py`, paths passed via `NIM_DMG_*` env vars) writes the Finder view settings directly — gradient background from `packaging/macos/dmg-background.png`, app icon and Applications drop link side by side — without needing a GUI session; a plain `hdiutil` image with an `/Applications` symlink is the fallback. Linux needs nothing: file-manager launches already open no terminal.

## nim-claude: Architecture

A single binary with two halves sharing one tokio multi-thread runtime, created in `src/main.rs`:

- **Proxy server** (`src/proxy/server.rs`): axum on `127.0.0.1:<port>` exposing `POST /v1/messages`, `POST /v1/messages/count_tokens`, `GET /v1/models` (local model list for gateway discovery — costs no RPM), and `GET /health`. Spawned as a background task; bind/serve failures surface in the GUI as a Failed status instead of exiting.
- **GUI** (`src/app.rs`): eframe/egui runs on the main thread with tabs Status / Provider / Integrations / Logs.

Request flow (`/v1/messages`): parse Anthropic body → `translate::anthropic_to_openai_request` → force `stream: false` upstream → `nim::complete` → if the client asked for streaming, replay the **complete** answer as Anthropic SSE events (`streamed_events_from_response`); otherwise return translated JSON. This "buffered streaming" design avoids a `futures-util` dependency; switching to true incremental streaming would require adding one (user approval needed).

Key cross-cutting mechanisms:

- **40 RPM limiter** (`proxy/limiter.rs`): a sliding-window limiter built from a pure `plan_admission(timestamps, now, max, window)` function plus a thin async interpreter. **Every** NIM call goes through `limiter.acquire()` — proxy requests, GUI model-list fetches, save-time speed probes, and the startup reachability check — so the RPM gauge on the Status tab reflects all of them.
- **Shared state** (`proxy/state.rs`): `Arc<AppState>` carries the settings (`Mutex<ProxySettings>`), the limiter, atomic request counters, cumulative token usage, and upstream wall time (both feed the Status tab's token totals and lifetime average tok/s via `counters.record_usage` from the server), server status, and the in-window RPM count for the GUI gauge. Poisoned mutexes are recovered from, never unwrapped.
- **NIM client** (`proxy/nim.rs`): the single point where the provider is contacted (`list_models`, `complete`, `speed_probe` for tok/s). Errors map to Anthropic error types in the server (`nim_error_response`).
- **Config** (`config.rs`): `ProxySettings` persisted to `~/.nim-claude/config.json`; `is_complete()` gates the startup reachability check (a `speed_probe` reported to the Logs tab).
- **Integrations** (`integrations.rs`): connects Claude Code surfaces to the proxy by writing their config files (onboarding flag in `~/.claude.json`; VS Code `settings.json` env entries; Claude Desktop third-party gateway config). Writes are atomic (temp + rename), merge with unrelated keys preserved, and use a **placeholder auth token** — the proxy ignores incoming auth headers, so the real NIM key never leaks into client config files. Strict JSON only: JSONC (comments) files are reported as unsupported rather than parsed. The onboarding card also renders `cli_launch_command(port)` — an OS-specific one-liner (POSIX vs PowerShell) users can copy to launch the terminal `claude` CLI against the proxy.
- **Logging** (`logging.rs`): a bounded in-memory ring buffer (`LogBuffer`) behind the `log` crate — capped at 1 000 lines _and_ 4 000 chars per line (`MAX_LOG_LINE_CHARS`), so worst-case memory stays a few MB. The Logs tab renders it, including a dropped-lines notice.

GUI ↔ background task pattern (used throughout `app.rs`): background tasks write results into an `Arc<Mutex<Option<Outcome>>>` slot; the GUI drains it every frame and flips `Arc<AtomicBool>` busy flags to disable buttons while work is in flight. Guards make every-frame calls idempotent (e.g. model-list fetch fires once per API key).

egui 0.38 API differs from most tutorials: the `eframe::App` trait method is `ui(&mut self, ui: &mut egui::Ui, frame)` (not `update(ctx, frame)`), top panels are `egui::Panel::top(id).show(ui, …)`, and `CentralPanel::default().show(ui, …)` takes `&mut Ui`. `ComboBox` does not implement `Widget`, so disabled dropdown states render as disabled `Button`s.

**Bash hook gotcha:** the workspace `PreToolUse` hook blocks any Bash command containing the NIM domain in URL form. In shell commands, assemble the hostname at runtime (`host="integrate.api.nvidia"; host="${host}.com"`). The literal URL in Rust source files is fine.

## API Limitations & Data Privacy Rules (NVIDIA NIM Free Tier)

### Data Privacy Warning

- Do NOT send sensitive, corporate, or proprietary code/data to the NVIDIA NIM free hosted tier.
- NVIDIA may use prompts and responses submitted through the free tier to train or improve their models.
- Use mock data or anonymized code snippets for development and testing.
- If this session itself is routed through the NIM gateway, everything typed — including pasted code — goes to NVIDIA. Privacy is ultimately your responsibility at the keyboard.

### Rate Limit & Throttling Rules

- Rate Limit: Max 40 RPM (Requests Per Minute) on https://integrate.api.nvidia.com/v1.
- What counts as a request: Each assistant turn makes one API request. Tool calls (file reads, searches, edits, bash) within a turn do not count separately — but each round-trip turn does.
- Behavior on Rate Limit (429 Error):
  - If a 429 Too Many Requests error occurs, stop and wait (exponential backoff) before retrying.
- Workflow Guidelines for the Agent:
  - Batch independent tool calls into a single message to minimize round-trip turns.
  - Avoid running multiple subagents or workflows in parallel — each runs its own independent API session and multiplies the request rate. If subagents are needed, run them sequentially.
  - Do work directly in the main thread where possible; minimize unnecessary multi-turn loops.

### Enforcement

These rules are mechanically enforced via `.claude/settings.json` (hooks/permissions), not just by prompting:

- Direct requests to `integrate.api.nvidia.com` from Bash or WebFetch are hard-blocked.
- Prompts exceeding ~40 per rolling 60s window (per session) are blocked with a backoff notice; a warning is shown to the user from prompt #35.
- Note: the model calls of the agent session itself (NIM gateway traffic) cannot be intercepted by hooks — the RPM cap is approximated by user-prompt count. **Privacy of session content is ultimately your responsibility at the keyboard.**

## Enforcement Architecture

`settings.json` enforces four rules through three mechanisms; understanding the division of labor matters before changing any of them:

| Mechanism                         | File                                  | How it works                                                                                                                                                                                                                                                                                                                                                                                    |
| --------------------------------- | ------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `PreToolUse` hook, matcher `Bash` | `.claude/hooks/block-nim-endpoint.sh` | Reads the tool-call JSON from stdin; blocks (exit 2 + stderr) only when the domain appears in **URL form** in the scheme's host/authority part (`https?://<authority>` up to the first `/`, case-insensitive) — e.g. `curl https://...` or a `base_url` string. Plain-text mentions (local `grep`/`echo` of the hostname) and URLs where the domain appears only as a path segment pass through |
| `UserPromptSubmit` hook           | `.claude/hooks/rate-limit.sh`         | Counts user prompts per rolling 60s window; state file `${TMPDIR}/nim-rpm-<session_id>`. Prompt #41 → exit 2 with wait time; #35+ → stderr warning. `session_id` is sanitized to `[[:alnum:]-]` before use as a filename                                                                                                                                                                        |
| Permission deny                   | `.claude/settings.json`               | Two deny rules: `WebFetch(domain:integrate.api.nvidia.com)` and the `Workflow` tool are denied outright                                                                                                                                                                                                                                                                                         |

The two hooks and the prompt-level rules in the sections above are deliberately redundant: hooks cover the realistic mistakes mechanically; prompt rules cover what hooks cannot see (the session's own model traffic, subagent request multiplication).

## Verifying the Hooks

The hooks have no test suite of their own (unlike the Cargo project, whose tests cover only Rust code). Verify hook changes directly:

```bash
# Syntax check
bash -n .claude/hooks/block-nim-endpoint.sh .claude/hooks/rate-limit.sh

# Behavioral test: pipe a synthetic PreToolUse/UserPromptSubmit JSON into the script
# and check the exit code. Expected: 2 = blocked, 0 = pass.
printf '{"tool_input":{"command":"curl https://EXAMPLE/v1"}}' | bash .claude/hooks/block-nim-endpoint.sh
```

**Critical gotcha when writing these tests:** the `PreToolUse` hook scans the _text of every Bash command_, including test commands themselves. A test string containing the domain in URL form will get the test command blocked by the live hook. Assemble the hostname at runtime so the literal string never appears in URL form in your command:

```bash
host="integrate.api.nvidia"; host="${host}.com"   # then embed ${host}, never the literal URL
```

## Root Documentation Rules

- Everything except translated READMEs is in English.
- `README-ko.md` (Korean), `README-ja.md` (Japanese), and `README-zh.md` (Chinese) are full translations of `README.md`. **Whenever `README.md` is updated, update all three translations in the same change**, keeping 1:1 structural sync: same sections, same Getting Started commands, and an identical language-switcher block right after the title (current language unlinked, the other three linked).
- Root docs are formatted with Prettier: `npx prettier --check README*.md CLAUDE.md CONTRIBUTING.md`.
