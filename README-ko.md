# nim-claude

[English](README.md) | 한국어 | [日本語](README-ja.md) | [简体中文](README-zh.md)

[Claude Code](https://claude.com/claude-code)를 **NVIDIA NIM 무료 호스팅 티어**에서 동작하게 만드는 크로스 플랫폼 데스크톱 앱입니다 — 40 RPM 강제, 프로바이더 설정, 실시간 모니터링 GUI를 갖춘 로컬 Anthropic 호환 프록시입니다.

```
Claude Code ──Anthropic API──▶ nim-claude ──OpenAI API──▶ NVIDIA NIM
                              (127.0.0.1:8090)
                               ├─ translates Anthropic ⇄ OpenAI Chat Completions
                               ├─ enforces the free tier's 40 RPM limit
                               └─ GUI: Status · Provider · Integrations · Logs
```

> [!WARNING]
> **개인정보 유의:** NVIDIA는 무료 티어로 제출된 프롬프트와 응답을 모델 학습·개선에 사용할 수 있습니다. 민감하거나 사내·소유권이 있는 코드나 데이터는 이 프록시로 절대 전송하지 마세요.

## Why

NIM 무료 티어는 OpenAI Chat Completions 프로토콜로 통신하며 요청이 40 RPM으로 제한됩니다 — 두 가지 모두 Claude Code 단독으로는 처리할 수 없습니다. nim-claude는 이 두 격차를 하나의 네이티브 바이너리로 해소합니다:

- **프로토콜 브리지** — Anthropic Messages API(`/v1/messages`)를 로컬에서 노출하고, 툴 호출·시스템 프롬프트·토큰 카운트를 포함해 NIM의 OpenAI 호환 엔드포인트로 번역합니다.
- **레이트 리밋 보호** — 슬라이딩 윈도우 리미터가 요청을 큐잉해 Claude Code의 버스트가 NIM의 429를 유발하지 않게 합니다. 프록시 트래픽, 모델 목록 조회, 연결 프로브까지 _모든_ NIM 호출이 이 리미터를 통과합니다.
- **가시성** — GUI에 서버 상태, 요청 카운터, RPM 사용량, 토큰 총량, 평균 tok/s, 전체 로그가 표시되어 프로바이더에 무엇이 전달되는지 항상 알 수 있습니다.

## Features

- **Provider 탭** — NIM API 키를 설정하면 모델 목록을 NIM에서 실시간으로 가져오고 연결을 자동 테스트합니다. 저장 시에는 선택한 모델의 처리량(tok/s)을 측정한 뒤 설정을 저장합니다.
- **시작 검사** — 저장된 설정이 완전하면 앱이 실행될 때 설정된 모델을 검증하고 도달 가능 여부와 tok/s를 Logs 탭에 보고합니다.
- **Status 탭** — 서버 상태, 요청 카운터(ok/failed), 실시간 40 RPM 게이지, 누적 토큰 사용량(입력/출력), 누적 평균 tok/s.
- **Integrations 탭** — Claude Code 서페이스의 원클릭 설정:
  - **Onboarding** — Claude Code의 첫 실행 설정을 완료 처리하고, 프록시를 통해 `claude` CLI를 사용하는 복사 가능한 실행 커맨드를 보여줍니다.
  - **VS Code** — Claude Code 확장이 프록시로 라우팅되도록 설정합니다.
  - **Desktop 앱** — Claude 데스크톱 앱용 서드파티 추론 게이트웨이 설정을 작성합니다.
- **Logs 탭** — 상한이 있는 인메모리 로그(최신 1,000줄, 긴 줄은 잘림)와 드롭된 줄 수 표시.
- **스트리밍** — Anthropic SSE 이벤트를 Claude Code에 충실하게 재생합니다(업스트림은 버퍼링되므로 툴 호출과 순서는 항상 정확합니다).

## Getting Started

### Prerequisites

- Rust 툴체인 (1.85 이상, 1.99에서 빌드·테스트) — [rustup](https://rustup.rs)으로 설치
- NVIDIA NIM API 키 — <https://build.nvidia.com>에서 무료 발급

### Build and run

```bash
cargo run --release
```

프록시가 `http://127.0.0.1:8090`에서 시작되고 GUI가 열립니다.

### 프로바이더 설정

1. **Provider** 탭을 열고 NIM API 키를 붙여넣습니다.
2. 키 필드에서 포커스가 벗어나면 모델 목록이 자동으로 로드됩니다 — 모델을 선택하세요.
3. **Save**를 클릭합니다. 앱이 모델의 처리량을 측정한 뒤 설정을 `~/.nim-claude/config.json`에 저장합니다.

### Claude Code 연결

| 서페이스           | 방법                                                                                                                                              |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `claude` CLI       | Integrations 탭의 onboarding 카드에서 실행 커맨드를 복사: `ANTHROPIC_BASE_URL=http://127.0.0.1:8090 ANTHROPIC_AUTH_TOKEN=nim-claude-local claude` |
| VS Code 확장       | Integrations 탭 → **Claude Code in VS Code** → Connect                                                                                            |
| Claude 데스크톱 앱 | Integrations 탭 → **Claude Code in App** → Connect (서드파티 게이트웨이 지원 빌드 필요, 연결 후 앱 재시작)                                        |
| 첫 실행 설정       | Integrations 탭 → **Claude Code onboarding** → Mark setup complete                                                                                |

> [!NOTE]
> 프록시는 수신 credential을 검사하지 않습니다 — 통합 기능은 플레이스홀더 토큰 `nim-claude-local`을 설치하며, 실제 NIM 키가 nim-claude 자신의 설정 파일 밖으로 나가는 일은 없습니다.

## Configuration

설정은 `~/.nim-claude/config.json`에 저장됩니다:

```json
{
  "base_url": "https://integrate.api.nvidia.com/v1",
  "api_key": "nvapi-…",
  "model": "meta/llama-3.3-70b-instruct",
  "port": 8090
}
```

| 필드       | 의미                             | 기본값                        |
| ---------- | -------------------------------- | ----------------------------- |
| `base_url` | NIM의 OpenAI 호환 엔드포인트     | NIM 호스팅 티어               |
| `api_key`  | NVIDIA NIM API 키                | —                             |
| `model`    | 모든 요청이 라우팅되는 단일 모델 | `meta/llama-3.3-70b-instruct` |
| `port`     | 로컬 프록시 포트                 | `8090`                        |

프록시 엔드포인트: `POST /v1/messages`, `POST /v1/messages/count_tokens`, `GET /v1/models`, `GET /health`.

## Rate limiting behavior

- NIM 무료 티어는 **분당 40 요청**까지 허용되며, nim-claude는 60초 슬라이딩 윈도우로 이를 강제합니다.
- 한도를 초과한 요청은 실패하지 않고 **대기열에 쌓이다가** 용량이 확보되면 처리됩니다 — Claude Code는 그저 기다립니다.
- Status 탭에 실시간 윈도우 사용량이 표시되고 한도 근처에서 경고합니다.

## Development

```bash
cargo test                                          # unit tests
cargo test proxy::limiter                           # one module's tests
cargo fmt --all                                     # format
cargo clippy --all-targets -- -D warnings           # lint (warnings fail)
./scripts/ci.sh                                    # fmt check, clippy, test, build (local CI)
```

프로젝트 구조는 의도적으로 작게 유지됩니다: `src/proxy/`에 서버·번역·NIM 클라이언트·리미터·공유 상태가, `src/app.rs`에 egui GUI가, `src/integrations.rs`에 클라이언트 설정 파일 쓰기가, `src/config.rs`와 `src/logging.rs`에 영속화와 상한 로그 버퍼가 있습니다. 기여 시 [CLAUDE.md](CLAUDE.md)의 스킬 규칙을 따라주세요.

### Releases

릴리스 바이너리는 자동으로 빌드됩니다: `v*` 태그를 푸시하거나 [`.github/workflows/release.yml`](.github/workflows/release.yml)을 수동 실행하면 모든 타겟을 빌드해 GitHub 릴리스에 바이너리를 첨부합니다.

| 아티팩트                                             | 타겟                                                                        |
| ---------------------------------------------------- | --------------------------------------------------------------------------- |
| `nim-claude-macos-arm64.dmg` · `-x64` · `-universal` | macOS arm64 · macOS x64 · macOS universal (Intel + Apple Silicon)           |
| `nim-claude-windows-x64.exe` · `-arm64.exe`          | Windows x64 · Windows arm64                                                 |
| `nim-claude-linux-x64` · `-arm64`                    | Linux x64 · Linux arm64 — **완전 static** (musl): glibc 불필요, 모든 배포판 |

모든 릴리스 바이너리는 디버그 심볼이 제거된 최적화 빌드입니다 ([Cargo.toml](Cargo.toml)의 `[profile.release]`). 모든 macOS 아티팩트는 드래그해서 설치할 수 있는 DMG(열어서 nim-claude를 Applications로 드래그)이며, Windows 빌드는 콘솔 창 없이 GUI만 실행됩니다. 동일한 타겟을 로컬에서 빌드하려면 `./scripts/build-all.sh`를 실행하세요 — 타겟별 전제조건을 점검하고 호스트가 빌드할 수 없는 것은 건너뜁니다 (macOS에는 aarch64 mingw 툴체인이 없어 Windows arm64는 CI 전용입니다). 기본적으로 이전 빌드 결과를 지운 뒤(clean) 시작하며, `--no-clean`을 넘기면 빌드 캐시를 재사용합니다. 결과물은 `dist/`에 생성됩니다.

## License

[MIT](LICENSE)

## Acknowledgements

- 아키텍처와 통합 메커니즘은 [Free Claude Code](https://github.com/Alishahryar1/free-claude-code)(AGPL-3.0)에서 연구했으며, 설계 참고용으로만 사용했습니다 — nim-claude는 독립적인 Rust 구현입니다.
