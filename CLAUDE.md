# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What This Project Is

This project pairs [Claude Code](https://claude.com/claude-code) with the **NVIDIA NIM free hosted tier** (`https://integrate.api.nvidia.com/v1`). The `.claude/` configuration mechanically enforces the privacy and rate-limit rules in the sections below.

**If this project was created from the [claude-code-nim-template](https://github.com/leekyuhyuk/claude-code-nim-template):** replace this section with your project's description and your build/test commands — future agent sessions rely on it. The sections below (privacy rules, enforcement architecture, hook verification) still apply as-is. Template-repository maintenance rules live in [CONTRIBUTING.md](CONTRIBUTING.md) and do not apply to derived projects.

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

There is no build or test suite. Verify hook changes directly:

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
