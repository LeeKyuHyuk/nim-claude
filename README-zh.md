# nim-claude

[English](README.md) | [한국어](README-ko.md) | [日本語](README-ja.md) | 简体中文

一个跨平台桌面应用，让 [Claude Code](https://claude.com/claude-code) 运行在 **NVIDIA NIM 免费托管层**上 — 一个本地 Anthropic 兼容代理，提供 40 RPM 强制限制、提供商设置和实时监控 GUI。

```
Claude Code ──Anthropic API──▶ nim-claude ──OpenAI API──▶ NVIDIA NIM
                              (127.0.0.1:8090)
                               ├─ translates Anthropic ⇄ OpenAI Chat Completions
                               ├─ enforces the free tier's 40 RPM limit
                               └─ GUI: Status · Provider · Integrations · Logs
```

> [!WARNING]
> **隐私提醒：** NVIDIA 可能会使用通过免费层提交的提示词和响应来训练或改进其模型。切勿通过此代理发送敏感、公司内部或专有的代码和数据。

## Why

NIM 免费层使用 OpenAI Chat Completions 协议通信，并将请求限制在 40 RPM — 这两点 Claude Code 单独都无法处理。nim-claude 用一个原生二进制文件弥补了这两个差距：

- **协议桥接** — 在本地暴露 Anthropic Messages API（`/v1/messages`），并翻译到 NIM 的 OpenAI 兼容端点，包括工具调用、系统提示词和 token 计数。
- **速率限制保护** — 滑动窗口限流器将请求排队，使 Claude Code 的突发流量不会触发 NIM 的 429。_所有_ NIM 调用都经过它：代理流量、模型列表获取和连接探测。
- **可观测性** — GUI 显示服务器状态、请求计数器、RPM 使用量、token 总量、平均 tok/s 和完整日志，让你随时了解哪些内容到达了提供商。

## Features

- **Provider 标签页** — 设置 NIM API 密钥后，模型列表会从 NIM 实时获取，连接会自动测试。保存时会先探测所选模型的吞吐量（tok/s），然后持久化设置。
- **启动检查** — 如果保存的配置完整，应用会在启动时验证配置的模型，并将可达性和 tok/s 报告到 Logs 标签页。
- **Status 标签页** — 服务器状态、请求计数器（ok/failed）、实时 40 RPM 仪表、累计 token 使用量（输入/输出）和累计平均 tok/s。
- **Integrations 标签页** — 为 Claude Code 各入口提供一键配置：
  - **Onboarding** — 将 Claude Code 的首次运行设置标记为已完成，并显示通过代理使用 `claude` CLI 的可复制启动命令。
  - **VS Code** — 配置 Claude Code 扩展通过代理路由。
  - **Desktop 应用** — 为 Claude 桌面应用写入第三方推理网关配置。
- **Logs 标签页** — 有上限的内存日志（最新 1,000 行，长行会被截断）及丢弃行数提示。
- **流式传输** — Anthropic SSE 事件被忠实地回放给 Claude Code（上游为缓冲方式，因此工具调用和顺序始终正确）。

## Getting Started

### Prerequisites

- Rust 工具链（1.85+，在 1.99 上构建和测试）— 通过 [rustup](https://rustup.rs) 安装
- NVIDIA NIM API 密钥 — 在 <https://build.nvidia.com> 免费获取

### Build and run

```bash
cargo run --release
```

代理将在 `http://127.0.0.1:8090` 启动，GUI 随之打开。

### 配置提供商

1. 打开 **Provider** 标签页并粘贴你的 NIM API 密钥。
2. 焦点离开密钥输入框后，模型列表会自动加载 — 选择一个模型。
3. 点击 **Save**。应用会探测模型的吞吐量，然后将设置保存到 `~/.nim-claude/config.json`。

### 连接 Claude Code

| 入口            | 方法                                                                                                                                           |
| --------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| `claude` CLI    | 从 Integrations 标签页的 onboarding 卡片复制启动命令： `ANTHROPIC_BASE_URL=http://127.0.0.1:8090 ANTHROPIC_AUTH_TOKEN=nim-claude-local claude` |
| VS Code 扩展    | Integrations 标签页 → **Claude Code in VS Code** → Connect                                                                                     |
| Claude 桌面应用 | Integrations 标签页 → **Claude Code in App** → Connect（需要支持第三方网关的版本，连接后重启应用）                                             |
| 首次运行设置    | Integrations 标签页 → **Claude Code onboarding** → Mark setup complete                                                                         |

> [!NOTE]
> 代理不检查传入的凭据 — 集成功能安装的是占位符令牌 `nim-claude-local`，你的真实 NIM 密钥绝不会离开 nim-claude 自己的配置文件。

## Configuration

设置保存在 `~/.nim-claude/config.json`：

```json
{
  "base_url": "https://integrate.api.nvidia.com/v1",
  "api_key": "nvapi-…",
  "model": "meta/llama-3.3-70b-instruct",
  "port": 8090
}
```

| 字段       | 含义                       | 默认值                        |
| ---------- | -------------------------- | ----------------------------- |
| `base_url` | NIM 的 OpenAI 兼容端点     | NIM 托管层                    |
| `api_key`  | 你的 NVIDIA NIM API 密钥   | —                             |
| `model`    | 所有请求都路由到的单一模型 | `meta/llama-3.3-70b-instruct` |
| `port`     | 本地代理端口               | `8090`                        |

代理端点： `POST /v1/messages`、`POST /v1/messages/count_tokens`、`GET /v1/models`、`GET /health`。

## Rate limiting behavior

- NIM 免费层允许**每分钟 40 个请求**；nim-claude 用 60 秒滑动窗口强制执行此限制。
- 超出限额的请求不会失败，而是**排队**等待容量释放 — Claude Code 只需等待。
- Status 标签页显示实时窗口使用量，并在接近上限时警告。

## Development

```bash
cargo test                                          # unit tests
cargo test proxy::limiter                           # one module's tests
cargo fmt --all                                     # format
cargo clippy --all-targets -- -D warnings           # lint (warnings fail)
./scripts/ci.sh                                    # fmt check, clippy, test, build (local CI)
```

项目结构刻意保持精简： `src/proxy/` 包含服务器、翻译、NIM 客户端、限流器和共享状态；`src/app.rs` 是 egui GUI；`src/integrations.rs` 负责写入客户端配置文件；`src/config.rs` 和 `src/logging.rs` 处理持久化和有上限的日志缓冲。贡献请遵循 [CLAUDE.md](CLAUDE.md) 中的技能规则。

### Releases

发布二进制文件会自动构建：推送 `v*` 标签或手动运行 [`.github/workflows/release.yml`](.github/workflows/release.yml) 时，会构建所有目标并将二进制文件附加到 GitHub release。

| 产物                                                 | 目标                                                                             |
| ---------------------------------------------------- | -------------------------------------------------------------------------------- |
| `nim-claude-macos-arm64.dmg` · `-x64` · `-universal` | macOS arm64 · macOS x64 · macOS universal（Intel + Apple Silicon）               |
| `nim-claude-windows-x64.exe` · `-arm64.exe`          | Windows x64 · Windows arm64                                                      |
| `nim-claude-linux-x64` · `-arm64`                    | Linux x64 · Linux arm64 — **完全静态**（musl）：无需 glibc，可在任何发行版上运行 |

所有发布二进制均为去除调试符号的优化构建（[Cargo.toml](Cargo.toml) 中的 `[profile.release]`）。所有 macOS 产物均为拖拽安装的 DMG（打开后将 nim-claude 拖入 Applications），Windows 构建仅启动 GUI，不会打开控制台窗口。要在本地构建相同的目标集，请运行 `./scripts/build-all.sh` — 它会检查每个目标的前提条件，并跳过主机无法构建的目标（macOS 没有 aarch64 mingw 工具链，因此 Windows arm64 仅限 CI）。默认会先清理（clean）旧的构建产物再构建；传入 `--no-clean` 可复用构建缓存。输出位于 `dist/`。

## License

[MIT](LICENSE)

## Acknowledgements

- 架构与集成机制研究自 [Free Claude Code](https://github.com/Alishahryar1/free-claude-code)（AGPL-3.0），仅用作设计参考 — nim-claude 是独立的 Rust 实现。
