# Claude Code + NVIDIA NIM Free Tier — 프로젝트 템플릿

[ENGLISH](./README.md)
| [한국어](./README-ko.md)
| [中文版](./README-zh.md)
| [日本語版](./README-ja.md)

[Claude Code](https://claude.com/claude-code)와 **NVIDIA NIM free hosted tier**(`https://integrate.api.nvidia.com/v1`)를 함께 사용하는 프로젝트를 위한 스타터 템플릿입니다.

free tier의 API 제약과 데이터 프라이버시 규칙을 담은 `CLAUDE.md`와, 그중 가장 중요한 두 가지(엔드포인트 차단, 레이트 리밋)를 Claude Code 훅과 퍼미션으로 **기계적으로 강제**하는 `.claude/` 설정이 함께 들어 있습니다.

## 구성 요소

```
├── CLAUDE.md                          # 에이전트용 API 제약 & 프라이버시 규칙
├── README*.md                         # 프로젝트 문서 (영문 / 한국어 / 중국어 / 일본어)
├── CONTRIBUTING.md                    # 템플릿 저장소 문서 & 유지보수 규칙
├── LICENSE                            # MIT 라이선스
└── .claude/
    ├── settings.json                  # 퍼미션 + 훅 연결
    └── hooks/
        ├── block-nim-endpoint.sh      # NIM 엔드포인트로의 직접 요청 차단
        └── rate-limit.sh              # 40 RPM 제한 근사 강제
```

## 왜 필요한가

NVIDIA NIM free tier에는 코딩 에이전트와 함께 쓸 때 중요한 두 가지 특성이 있습니다:

1. **데이터 프라이버시** — NVIDIA는 free tier로 제출된 프롬프트와 응답을 모델 학습/개선에 사용할 수 있습니다. 민감한 코드나 사내 데이터를 보내면 안 됩니다.
2. **레이트 리밋** — 분당 최대 **40 요청(RPM)**. 429 응답 시에는 지수 백오프로 대기해야 합니다.

프롬프트 기반 규칙만으로는 에이전트(사람도 마찬가지)가 잊기 쉽습니다. 이 템플릿은 핵심 규칙을 하네스 자체에 강제로 걸어두어, 에이전트가 잘못 동작해도 규칙이 유지되도록 합니다.

## 강제 방식

| 규칙                                                     | 메커니즘                                                                       | 동작                                                                                                                                                                                                                             |
| -------------------------------------------------------- | ------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| NIM 엔드포인트 직접 호출 금지                            | `PreToolUse` 훅 ([block-nim-endpoint.sh](.claude/hooks/block-nim-endpoint.sh)) | `integrate.api.nvidia.com`을 URL 형태(`curl https://...`, `base_url` 문자열 등)로 대상으로 하는 Bash 명령은 실행 전에 차단. 호스트명을 텍스트로 언급하기만 하는 로컬 명령(예: `grep -rn "integrate.api.nvidia.com" src/`)은 통과 |
| NIM 엔드포인트 직접 호출 금지                            | 퍼미션 deny ([settings.json](.claude/settings.json))                           | 해당 도메인으로의 `WebFetch`를 아예 거부                                                                                                                                                                                         |
| Workflow 실행                                            | 퍼미션 deny ([settings.json](.claude/settings.json))                           | API 요청을 배로 늘리므로 `Workflow` 도구를 거부                                                                                                                                                                                  |
| 40 RPM 제한 (근사)                                       | `UserPromptSubmit` 훅 ([rate-limit.sh](.claude/hooks/rate-limit.sh))           | 세션별로 60초 롤링 윈도우 내 사용자 프롬프트 수를 카운트(상태는 `TMPDIR`에 저장). 41번째 프롬프트부터 대기 시간과 함께 차단, 35번째부터 사용자에게 경고 표시                                                                     |
| 툴 호출 배치 실행, 서브에이전트 순차 실행, 429 시 백오프 | `CLAUDE.md` (프롬프트 레벨)                                                    | 소프트 가이던스 — 기계적 강제 아님                                                                                                                                                                                               |

## 시작하기

1. 이 저장소를 GitHub 템플릿으로 사용하거나(**Use this template** 버튼), 클론하여 새 프로젝트를 시작하세요:

   ```bash
   git clone https://github.com/leekyuhyuk/claude-code-nim-template.git <new-project>
   cd <new-project>
   ```

   템플릿 버튼 대신 클론을 사용했다면, 첫 push 전에 리모트를 자신의 저장소로 지정하세요:

   ```bash
   git remote set-url origin https://github.com/<you>/<new-project>.git
   ```

2. 훅 스크립트에 실행 권한이 있는지 확인하세요(기본적으로 있음; 파일을 수동으로 복사한 경우 재확인):

   ```bash
   chmod +x .claude/hooks/*.sh
   ```

3. 프로젝트 디렉터리에서 Claude Code를 실행하세요. `CLAUDE.md`의 규칙이 자동으로 로드되고, 훅이 첫 세션부터 활성화됩니다.

4. 평소처럼 프로젝트를 개발하세요 — 소스 코드와 빌드/테스트 명령, 아키텍처 노트를 `CLAUDE.md`에 추가하면 이후 에이전트 세션이 해당 컨텍스트를 활용할 수 있습니다. README 파일들과 `CONTRIBUTING.md`는 템플릿 자체를 설명하는 문서이므로, 자기 프로젝트의 문서로 교체하세요.

## 커스터마이징

- **다른 RPM 제한** — `.claude/hooks/rate-limit.sh`의 임계값(`-gt 40` 차단, `-ge 35` 경고)과 `CLAUDE.md`의 관련 설명을 수정하세요.
- **유료 티어 또는 다른 프로바이더** — 프라이버시 경고와 레이트 리밋은 free tier 전용입니다. 해당하지 않으면 `CLAUDE.md`의 규칙 섹션과 `.claude/`의 훅/퍼미션을 삭제하세요.
- **다른 모델 설정** — `.claude/settings.json`에는 현재 퍼미션과 훅만 들어 있습니다. 필요에 따라 모델/환경 설정을 추가하세요.

## 한계 (사용 전 필독)

- **에이전트 세션 자체의 모델 트래픽은 가로챌 수 없습니다.** Claude Code 자체가 NIM 게이트웨이를 통해 라우팅된다면, 입력하는 모든 프롬프트(붙여넣은 민감한 코드 포함)는 NVIDIA로 전송됩니다. 훅은 에이전트가 *툴을 통해 추가 요청*을 보내는 것만 막을 뿐입니다. 세션 내용의 프라이버시는 결국 입력하는 사람의 책임입니다.
- **RPM 강제는 근사치입니다.** 훅은 실제 API 요청이 아닌 *사용자 프롬프트 수*를 카운트합니다. 서브에이전트 실행과 멀티턴 루프는 카운터를 늘리지 않으면서 실제 요청을 배로 늘립니다. `CLAUDE.md`가 서브에이전트 순차 실행과 툴 호출 배치를 지시하지만 이 부분은 프롬프트 레벨입니다.
- **Bash 차단은 URL 컨텍스트 매칭으로, 완벽하지 않습니다.** 훅은 도메인이 URL 형태로 나타나는 명령만 차단하므로, 로컬 검색(예: `grep -rn "integrate.api.nvidia.com" src/`)은 막지 않습니다. 그 대가로 호스트명을 동적으로 조립하는 명령(변수, 인코딩 등)이나 URL 형태 없이 헤더로 대상을 지정하는 변형(예: `curl -H 'Host: integrate.api.nvidia.com' ...`)은 훅을 우회할 수 있습니다. 다만 실제로 일어나기 쉬운 실수 — `curl https://integrate.api.nvidia.com/...` 직접 호출이나 해당 도메인을 가리키는 `base_url` — 는 확실히 잡아냅니다.

## 감사의 말

이 템플릿은 [Alishahryar1](https://github.com/Alishahryar1)님의 [free-claude-code](https://github.com/alishahryar1/free-claude-code)와 NVIDIA NIM free tier에서 제공하는 **GLM 5.3 Flash**를 사용해서 만들어졌습니다.
