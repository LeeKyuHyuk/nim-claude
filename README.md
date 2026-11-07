# Claude Code + NVIDIA NIM Free Tier — Project Template

[ENGLISH](./README.md)
| [한국어](./README-ko.md)
| [中文版](./README-zh.md)
| [日本語版](./README-ja.md)

A starter template for projects developed with [Claude Code](https://claude.com/claude-code) against the **NVIDIA NIM free hosted tier** (`https://integrate.api.nvidia.com/v1`).

It ships with a `CLAUDE.md` containing the free tier's API constraints and data privacy rules, plus a `.claude/` configuration that **mechanically enforces** the two most important ones — endpoint blocking and rate limiting — via Claude Code hooks and permissions.

## What's Included

```
├── CLAUDE.md                          # API constraints & privacy rules for the agent
├── README*.md                         # Project docs (English / Korean / Chinese / Japanese)
├── CONTRIBUTING.md                    # Template repo doc & maintenance rules
├── LICENSE                            # MIT license
└── .claude/
    ├── settings.json                  # Permissions + hook wiring
    └── hooks/
        ├── block-nim-endpoint.sh      # Blocks direct requests to the NIM endpoint
        └── rate-limit.sh              # Approximates the 40 RPM cap
```

## Why

The NVIDIA NIM free tier has two properties that matter when pairing with a coding agent:

1. **Data privacy** — NVIDIA may use prompts and responses submitted through the free tier to train or improve their models. Sensitive, corporate, or proprietary code/data should never be sent to it.
2. **Rate limiting** — max **40 requests per minute (RPM)**. 429 responses require exponential backoff.

Prompt-based rules alone are easy for an agent (or a human) to forget. This template enforces the critical rules in the harness itself, so they hold even when the agent misbehaves.

## How Enforcement Works

| Rule                                                          | Mechanism                                                                        | Behavior                                                                                                                                                                                                                                                             |
| ------------------------------------------------------------- | -------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| No direct calls to the NIM endpoint                           | `PreToolUse` hook ([block-nim-endpoint.sh](.claude/hooks/block-nim-endpoint.sh)) | Bash commands that target `integrate.api.nvidia.com` in URL form (e.g. `curl https://...`, a `base_url` string) are blocked before execution. Local commands that merely mention the hostname as text (e.g. `grep -rn "integrate.api.nvidia.com" src/`) pass through |
| No direct calls to the NIM endpoint                           | Permission deny ([settings.json](.claude/settings.json))                         | `WebFetch` to the domain is denied outright                                                                                                                                                                                                                          |
| Workflow runs                                                 | Permission deny ([settings.json](.claude/settings.json))                         | The `Workflow` tool is denied, since it multiplies API requests                                                                                                                                                                                                      |
| 40 RPM cap (approximate)                                      | `UserPromptSubmit` hook ([rate-limit.sh](.claude/hooks/rate-limit.sh))           | Counts user prompts per rolling 60s window (per session, state stored in `TMPDIR`). Prompt #41 is blocked with a wait time; a warning is shown to the user from prompt #35                                                                                           |
| Batch tool calls, run subagents sequentially, back off on 429 | `CLAUDE.md` (prompt-level)                                                       | Soft guidance — not mechanically enforced                                                                                                                                                                                                                            |

## Getting Started

1. Use this repository as a GitHub template (**Use this template** button), or clone it and start a new project:

   ```bash
   git clone https://github.com/leekyuhyuk/claude-code-nim-template.git <new-project>
   cd <new-project>
   ```

   If you cloned the template (rather than using the button), point the remote at your own repository before the first push:

   ```bash
   git remote set-url origin https://github.com/<you>/<new-project>.git
   ```

2. Make sure the hook scripts are executable (they are by default; re-check after copying files manually):

   ```bash
   chmod +x .claude/hooks/*.sh
   ```

3. Launch Claude Code in the project directory. The rules in `CLAUDE.md` load automatically, and the hooks activate from the first session.

4. Build your project as usual — add your source code, build/test commands, and architecture notes to `CLAUDE.md` so future agent sessions have that context. The README files and `CONTRIBUTING.md` describe the template itself; replace them with your project's documentation.

## Customization

- **Different RPM limit** — edit the thresholds in `.claude/hooks/rate-limit.sh` (`-gt 40` to block, `-ge 35` to warn) and the matching note in `CLAUDE.md`.
- **Paid tier or another provider** — the privacy warning and rate limit are free-tier specific. Delete the rules section in `CLAUDE.md` and the hooks/permissions in `.claude/` if they don't apply.
- **Different model config** — `.claude/settings.json` currently contains only permissions and hooks; add your model/environment settings there as needed.

## Limitations (Read Before Trusting It)

- **The agent session's own model traffic cannot be intercepted.** If Claude Code itself is routed through the NIM gateway, every prompt you type — including any sensitive code you paste — goes to NVIDIA. The hooks only block the agent from _making additional requests_ to the endpoint via its tools. Privacy of session content is ultimately your responsibility at the keyboard.
- **RPM enforcement is an approximation.** The hook counts _user prompts_, not actual API requests. Subagent runs and multi-turn loops multiply real requests without increasing the counter. `CLAUDE.md` instructs the agent to run subagents sequentially and batch tool calls, but that part is prompt-level, not enforced.
- **Bash blocking is URL-context matching, not airtight.** The hook only blocks commands where the domain appears in URL form, so local searches (e.g. `grep -rn "integrate.api.nvidia.com" src/`) are not blocked. In exchange, a command that assembles the hostname dynamically (variables, encoding) or targets it via headers without a URL (e.g. `curl -H 'Host: integrate.api.nvidia.com' ...`) can slip past. It reliably stops the realistic mistake scenario: a direct `curl https://integrate.api.nvidia.com/...` call or a `base_url` pointing at the domain.

## Acknowledgments

This template was built with [free-claude-code](https://github.com/alishahryar1/free-claude-code) by [Alishahryar1](https://github.com/Alishahryar1), running **GLM 5.3 Flash** served through the NVIDIA NIM free tier.
