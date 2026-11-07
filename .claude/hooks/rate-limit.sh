#!/bin/bash
# Approximate enforcement of the CLAUDE.md 40 RPM cap (UserPromptSubmit).
# Counts user prompts within a rolling 60s window; blocks from the 41st,
# shows a warning to the user from the 35th. Per-session state lives in TMPDIR
# so the repository stays clean.

input=$(cat)

# Extract session_id from the stdin JSON; strip characters unsafe for a
# filename (keeps [A-Za-z0-9-] only). Fall back to a shared key when missing.
session_id=$(printf '%s' "$input" | sed -n 's/.*"session_id"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | tr -cd '[:alnum:]-')
[ -n "$session_id" ] || session_id="default"

state="${TMPDIR:-/tmp}/nim-rpm-$session_id"
now=$(date +%s)
cutoff=$((now - 60))

echo "$now" >> "$state"

# Prune entries older than 60 seconds
awk -v c="$cutoff" '$1 > c' "$state" > "${state}.tmp" && mv "${state}.tmp" "$state"

count=$(wc -l < "$state" | tr -d ' ')

if [ "$count" -gt 40 ]; then
  oldest=$(head -1 "$state")
  wait=$((oldest + 60 - now))
  [ "$wait" -lt 1 ] && wait=1
  echo "[40 RPM exceeded] More than 40 prompts in the last 60 seconds (NVIDIA NIM free tier limit). Please retry in about ${wait} seconds." >&2
  exit 2
fi

if [ "$count" -ge 35 ]; then
  echo "[RPM warning] ${count} prompts in the last 60 seconds (limit: 40). Per the CLAUDE.md guidance, batch independent work and cut unnecessary turns." >&2
fi

exit 0
