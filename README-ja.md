# nim-claude

[English](README.md) | [한국어](README-ko.md) | 日本語 | [简体中文](README-zh.md)

[Claude Code](https://claude.com/claude-code)を**NVIDIA NIM無料ホスティングティア**で動かすためのクロスプラットフォームデスクトップアプリです。40 RPMの強制、プロバイダー設定、ライブ監視GUIを備えたローカルのAnthropic互換プロキシです。

```
Claude Code ──Anthropic API──▶ nim-claude ──OpenAI API──▶ NVIDIA NIM
                              (127.0.0.1:8090)
                               ├─ translates Anthropic ⇄ OpenAI Chat Completions
                               ├─ enforces the free tier's 40 RPM limit
                               └─ GUI: Status · Provider · Integrations · Logs
```

> [!WARNING]
> **プライバシーに関する注意：** NVIDIAは、無料ティアに送信されたプロンプトと応答をモデルの学習や改善に使用する場合があります。機密情報、社内コード、所有権のあるデータをこのプロキシ経由で送信しないでください。

## Why

NIM無料ティアはOpenAI Chat Completionsプロトコルで通信し、リクエストは40 RPMに制限されています — どちらもClaude Code単独では対応できません。nim-claudeはこの両方のギャップを単一のネイティブバイナリで埋めます:

- **プロトコルブリッジ** — Anthropic Messages API(`/v1/messages`)をローカルで公開し、ツール呼び出し・システムプロンプト・トークンカウントを含めてNIMのOpenAI互換エンドポイントへ翻訳します。
- **レート制限の保護** — スライディングウィンドウリミッターがリクエストをキューイングし、Claude CodeのバーストがNIMの429を引き起こさないようにします。プロキシトラフィック、モデル一覧の取得、接続プローブを含む_すべての_NIM呼び出しがこのリミッターを経由します。
- **可視性** — GUIにサーバー状態、リクエストカウンター、RPM使用量、トークン合計、平均tok/s、完全なログが表示され、プロバイダーに何が届いたかを常に把握できます。

## Features

- **Providerタブ** — NIM APIキーを設定すると、モデル一覧をNIMからライブ取得し、接続を自動テストします。保存時には選択したモデルのスループット(tok/s)を計測してから設定を永続化します。
- **起動時チェック** — 完全な保存済み設定がある場合、起動時に設定済みモデルを検証し、到達可能性とtok/sをLogsタブに報告します。
- **Statusタブ** — サーバー状態、リクエストカウンター(ok/failed)、ライブの40 RPMゲージ、累積トークン使用量（入力/出力）、累積平均tok/s。
- **Integrationsタブ** — Claude Codeサーフェスのワンクリック設定：
  - **Onboarding** — Claude Codeの初回セットアップを完了済みにし、プロキシ経由で`claude` CLIを使うためのコピー可能な起動コマンドを表示します。
  - **VS Code** — Claude Code拡張機能がプロキシ経由でルーティングするよう設定します。
  - **Desktopアプリ** — Claudeデスクトップアプリ用のサードパーティ推論ゲートウェイ設定を書き込みます。
- **Logsタブ** — 上限付きインメモリログ（最新1,000行、長い行は切り詰め）とドロップ行数の表示。
- **ストリーミング** — Anthropic SSEイベントをClaude Codeへ忠実にリプレイします（上流はバッファリングされるため、ツール呼び出しと順序は常に正確です）。

## Getting Started

### Prerequisites

- Rustツールチェーン（1.85以上、動作確認は1.99）— [rustup](https://rustup.rs)でインストール
- NVIDIA NIM APIキー — <https://build.nvidia.com>で無料取得

### Build and run

```bash
cargo run --release
```

プロキシが`http://127.0.0.1:8090`で起動し、GUIが開きます。

### プロバイダーの設定

1. **Provider**タブを開き、NIM APIキーを貼り付けます。
2. キーフィールドからフォーカスが外れるとモデル一覧が自動で読み込まれます — モデルを選択してください。
3. **Save**をクリックします。アプリがモデルのスループットを計測し、設定を`~/.nim-claude/config.json`に保存します。

### Claude Codeの接続

| サーフェス               | 方法                                                                                                                                                 |
| ------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `claude` CLI             | IntegrationsタブのOnboardingカードから起動コマンドをコピー： `ANTHROPIC_BASE_URL=http://127.0.0.1:8090 ANTHROPIC_AUTH_TOKEN=nim-claude-local claude` |
| VS Code拡張機能          | Integrationsタブ → **Claude Code in VS Code** → Connect                                                                                              |
| Claudeデスクトップアプリ | Integrationsタブ → **Claude Code in App** → Connect（サードパーティゲートウェイ対応ビルドが必要、接続後にアプリを再起動）                            |
| 初回セットアップ         | Integrationsタブ → **Claude Code onboarding** → Mark setup complete                                                                                  |

> [!NOTE]
> プロキシは受信クレデンシャルを検査しません — 統合機能はプレースホルダートークン`nim-claude-local`をインストールし、実際のNIMキーがnim-claude自身の設定ファイルの外に出ることはありません。

## Configuration

設定は`~/.nim-claude/config.json`に保存されます：

```json
{
  "base_url": "https://integrate.api.nvidia.com/v1",
  "api_key": "nvapi-…",
  "model": "meta/llama-3.3-70b-instruct",
  "port": 8090
}
```

| フィールド | 意味                                               | デフォルト                    |
| ---------- | -------------------------------------------------- | ----------------------------- |
| `base_url` | NIMのOpenAI互換エンドポイント                      | NIMホスティングティア         |
| `api_key`  | NVIDIA NIM APIキー                                 | —                             |
| `model`    | すべてのリクエストがルーティングされる単一のモデル | `meta/llama-3.3-70b-instruct` |
| `port`     | ローカルプロキシのポート                           | `8090`                        |

プロキシエンドポイント： `POST /v1/messages`、`POST /v1/messages/count_tokens`、`GET /v1/models`、`GET /health`。

## Rate limiting behavior

- NIM無料ティアは**毎分40リクエスト**まで。nim-claudeは60秒のスライディングウィンドウでこれを強制します。
- 上限を超えたリクエストは失敗する代わりに**キューイング**され、空きができるまで待機します — Claude Codeは単に待つだけです。
- Statusタブにライブのウィンドウ使用量が表示され、上限近くで警告します。

## Development

```bash
cargo test                                          # unit tests
cargo test proxy::limiter                           # one module's tests
cargo fmt --all                                     # format
cargo clippy --all-targets -- -D warnings           # lint (warnings fail)
./scripts/ci.sh                                    # fmt check, clippy, test, build (local CI)
```

プロジェクト構造は意図的に小さく保たれています： `src/proxy/`にサーバー・翻訳・NIMクライアント・リミッター・共有状態、`src/app.rs`にegui GUI、`src/integrations.rs`にクライアント設定ファイルの書き込み、`src/config.rs`と`src/logging.rs`に永続化と上限付きログバッファがあります。コントリビューションは[CLAUDE.md](CLAUDE.md)のスキルルールに従ってください。

### Releases

リリースバイナリは自動的にビルドされます。`v*`タグをプッシュするか、[`.github/workflows/release.yml`](.github/workflows/release.yml)を手動実行すると、全ターゲットがビルドされGitHubリリースにバイナリが添付されます。

| アーティファクト                                     | ターゲット                                                                                  |
| ---------------------------------------------------- | ------------------------------------------------------------------------------------------- |
| `nim-claude-macos-arm64.dmg` · `-x64` · `-universal` | macOS arm64 · macOS x64 · macOS universal（Intel + Apple Silicon）                          |
| `nim-claude-windows-x64.exe` · `-arm64.exe`          | Windows x64 · Windows arm64                                                                 |
| `nim-claude-linux-x64` · `-arm64`                    | Linux x64 · Linux arm64 — **完全スタティック**（musl）：glibc不要、すべてのディストロで実行 |

すべてのリリースバイナリはデバッグシンボルを削除した最適化ビルドです（[Cargo.toml](Cargo.toml)の`[profile.release]`）。すべてのmacOSアーティファクトはドラッグ＆ドロップでインストールできるDMG（開いてnim-claudeをApplicationsへドラッグ）で、WindowsビルドはコンソールウィンドウなしでGUIだけを起動します。同じターゲットをローカルでビルドするには`./scripts/build-all.sh`を実行してください — ターゲットごとの前提条件を確認し、ホストがビルドできないものはスキップします（macOSにはaarch64 mingwツールチェーンがないため、Windows arm64はCI専用です）。デフォルトでは以前のビルド成果物を消去してから（clean）開始し、`--no-clean`を付けるとビルドキャッシュを再利用します。出力は`dist/`に生成されます。

## License

[MIT](LICENSE)

## Acknowledgements

- アーキテクチャと統合の仕組みは[Free Claude Code](https://github.com/Alishahryar1/free-claude-code)（AGPL-3.0）から研究しました。設計参考としてのみ使用しており、nim-claudeは独立したRust実装です。
