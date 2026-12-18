# nim-claude

English | [한국어](README-ko.md) | [日本語](README-ja.md) | [简体中文](README-zh.md)

A cross-platform desktop app that lets [Claude Code](https://claude.com/claude-code) run on the **NVIDIA NIM free hosted tier** — a local Anthropic-compatible proxy with 40 RPM enforcement, provider settings, and a live monitoring GUI.

```
Claude Code ──Anthropic API──▶ nim-claude ──OpenAI API──▶ NVIDIA NIM
                              (127.0.0.1:8090)
                               ├─ translates Anthropic ⇄ OpenAI Chat Completions
                               ├─ enforces the free tier's 40 RPM limit
                               └─ GUI: Status · Provider · Integrations · Logs
```

> [!WARNING]
> **Privacy:** NVIDIA may use prompts and responses submitted through the NIM free tier to train or improve their models. Never route sensitive, corporate, or proprietary code or data through this proxy.

## Why

The NIM free tier speaks the OpenAI Chat Completions protocol and caps requests at 40 RPM — neither of which Claude Code speaks or respects on its own. nim-claude bridges both gaps with a single native binary:

- **Protocol bridge** — exposes the Anthropic Messages API (`/v1/messages`) locally and translates to NIM's OpenAI-compatible endpoint, including tool calls, system prompts, and token counting.
- **Rate-limit safety** — a sliding-window limiter queues requests so Claude Code's bursts never trip NIM's 429s. _Every_ NIM call passes through it: proxy traffic, model-list fetches, and connection probes alike.
- **Visibility** — a GUI shows server status, request counters, RPM usage, token totals, average tok/s, and full logs, so you always know what reached the provider.

## Features

- **Provider tab** — set your NIM API key; the model list is fetched live from NIM, the connection is tested automatically, and saving probes your chosen model's throughput (tok/s) before persisting.
- **Startup check** — with a complete saved configuration, the app verifies the configured model at launch and reports reachability and tok/s to the Logs tab.
- **Status tab** — server status, request counters (ok/failed), a live 40 RPM gauge, cumulative token usage (input/output), and lifetime average tok/s.
- **Integrations tab** — one-click setup for Claude Code surfaces:
  - **Onboarding** — marks Claude Code's first-run setup complete, and shows a copyable launch command for using the `claude` CLI with the proxy.
  - **VS Code** — configures the Claude Code extension to route through the proxy.
  - **Desktop app** — writes the third-party inference gateway config for the Claude desktop app.
- **Logs tab** — bounded in-memory log (newest 1 000 lines, long lines truncated) with a dropped-lines notice.
- **Streaming** — Anthropic SSE events are replayed faithfully to Claude Code (buffered upstream, so tool calls and ordering are always correct).

## Getting Started

### Prerequisites

- The Rust toolchain (1.85+; built and tested on 1.99) — install via [rustup](https://rustup.rs)
- An NVIDIA NIM API key — free at <https://build.nvidia.com>

### Build and run

```bash
cargo run --release
```

The proxy starts on `http://127.0.0.1:8090` and the GUI opens.

### Configure the provider

1. Open the **Provider** tab and paste your NIM API key.
2. The model list loads automatically once focus leaves the key field — pick a model.
3. Click **Save**. The app probes the model's throughput, then persists the settings to `~/.nim-claude/config.json`.

### Connect Claude Code

| Surface            | How                                                                                                                                                          |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `claude` CLI       | Copy the launch command from the Integrations tab's onboarding card: `ANTHROPIC_BASE_URL=http://127.0.0.1:8090 ANTHROPIC_AUTH_TOKEN=nim-claude-local claude` |
| VS Code extension  | Integrations tab → **Claude Code in VS Code** → Connect                                                                                                      |
| Claude desktop app | Integrations tab → **Claude Code in App** → Connect (requires a build with third-party gateway support; restart the app afterwards)                          |
| First-run setup    | Integrations tab → **Claude Code onboarding** → Mark setup complete                                                                                          |

> [!NOTE]
> The proxy does not check incoming credentials — integrations install the placeholder token `nim-claude-local`, and your real NIM key never leaves nim-claude's own configuration file.

## Configuration

Settings live in `~/.nim-claude/config.json`:

```json
{
  "base_url": "https://integrate.api.nvidia.com/v1",
  "api_key": "nvapi-…",
  "model": "meta/llama-3.3-70b-instruct",
  "port": 8090
}
```

| Field      | Meaning                                | Default                       |
| ---------- | -------------------------------------- | ----------------------------- |
| `base_url` | NIM's OpenAI-compatible endpoint       | NIM hosted tier               |
| `api_key`  | Your NVIDIA NIM API key                | —                             |
| `model`    | The single model all requests route to | `meta/llama-3.3-70b-instruct` |
| `port`     | Local proxy port                       | `8090`                        |

Proxy endpoints: `POST /v1/messages`, `POST /v1/messages/count_tokens`, `GET /v1/models`, `GET /health`.

## Rate limiting behavior

- NIM's free tier allows **40 requests per minute**; nim-claude enforces this with a 60-second sliding window.
- Requests past the limit **queue** until capacity frees up rather than failing — Claude Code simply waits.
- The Status tab shows live window usage and warns near the cap.

## Development

```bash
cargo test                                          # unit tests
cargo test proxy::limiter                           # one module's tests
cargo fmt --all                                     # format
cargo clippy --all-targets -- -D warnings           # lint (warnings fail)
./scripts/ci.sh                                    # fmt check, clippy, test, build (local CI)
```

The project structure is intentionally small: `src/proxy/` holds the server, translation, NIM client, limiter, and shared state; `src/app.rs` is the egui GUI; `src/integrations.rs` writes client config files; `src/config.rs` and `src/logging.rs` handle persistence and the bounded log buffer. Contributions should follow the skill rules in [CLAUDE.md](CLAUDE.md).

### Releases

Release binaries are built automatically: pushing a `v*` tag (or running [`.github/workflows/release.yml`](.github/workflows/release.yml) manually) builds every target and attaches the binaries to a GitHub release.

| Artifact                                             | Targets                                                                         |
| ---------------------------------------------------- | ------------------------------------------------------------------------------- |
| `nim-claude-macos-arm64.dmg` · `-x64` · `-universal` | macOS arm64 · macOS x64 · macOS universal (Intel + Apple Silicon)               |
| `nim-claude-windows-x64.exe` · `-arm64.exe`          | Windows x64 · Windows arm64                                                     |
| `nim-claude-linux-x64` · `-arm64`                    | Linux x64 · Linux arm64 — **fully static** (musl): no glibc, runs on any distro |

All release binaries are optimized with debug symbols stripped (`[profile.release]` in [Cargo.toml](Cargo.toml)). Every macOS artifact is a drag-to-install DMG (open it and drag nim-claude into Applications), and Windows builds open the GUI only — no console window. To build the same set locally, run `./scripts/build-all.sh` — it checks the prerequisites of each target and skips what the host cannot build (Windows arm64 is CI-only, since macOS has no aarch64 mingw toolchain). It starts from a clean build (previous outputs are removed, like `make clean`); pass `--no-clean` to reuse the build cache. Output lands in `dist/`.

## License

[MIT](LICENSE)

## Acknowledgements

- Architecture and integration mechanics were studied from [Free Claude Code](https://github.com/Alishahryar1/free-claude-code) (AGPL-3.0), used as design reference only — nim-claude is an independent Rust implementation.
