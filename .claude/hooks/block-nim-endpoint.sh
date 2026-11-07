#!/bin/bash
# Enforce the CLAUDE.md data privacy rule (PreToolUse/Bash).
# Blocks Bash commands that target the NIM endpoint (integrate.api.nvidia.com)
# in URL form, i.e. the domain in the scheme's host/authority part (up to the
# first `/`) — e.g. `curl https://integrate.api.nvidia.com/...` or the domain
# embedded in a base_url string. Commands that merely mention the hostname as
# plain text (local searches like `grep -rn "integrate.api.nvidia.com" src/`)
# or URLs where the domain appears only as a path segment are allowed.
# stdin: PreToolUse JSON. On detection: exit 2 + stderr message → tool call is blocked.

input=$(cat)

if printf '%s' "$input" | grep -qiE 'https?://[^/"[:space:]]*integrate\.api\.nvidia\.com'; then
  cat >&2 <<'MSG'
[Blocked by the CLAUDE.md privacy rule]
Direct requests to the NVIDIA NIM free tier endpoint (integrate.api.nvidia.com) are not allowed.
Sensitive code/data could be transmitted — use local mocks/dummy data instead.
MSG
  exit 2
fi

exit 0
