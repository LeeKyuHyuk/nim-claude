# Harnesses & Messaging (`harnesses/`, `messaging/`)

## `harnesses/` — pointing 12 coding agents at FCC (20 files / ~2.6k lines)

This package rewrites each agent's configuration so its traffic goes through the FCC
proxy instead of the vendor API, and (reversibly) restores it on disconnect.

Structure by mechanism rather than by agent:

- [`environment.py`](../../../src/free_claude_code/harnesses/environment.py) —
  "shared child-only environment setup for native clients": builds the child-process
  env (`build_claude_proxy_env` style) with `ANTHROPIC_BASE_URL`-class overrides,
  loopback `NO_PROXY` bypass hosts, and credential plumbing. Key rule: *only the child*
  sees the proxy env — the parent shell is never polluted.
- [`claude.py`](../../../src/free_claude_code/harnesses/claude.py) — Claude Code
  policy: `claude_proxy_values()` / `build_claude_proxy_env()`, auto-compact window
  override (`CLAUDE_CODE_AUTO_COMPACT_WINDOW = "190000"`), binary name, onboarding
  (`claude_onboarding.py`) and VS Code/JetBrains/desktop integration glue
  (`claude_integration.py`, `claude_desktop_integration.py`).
- [`codex.py`](../../../src/free_claude_code/harnesses/codex.py) — Codex provider
  config (`codex_config_values/args`, `prepare_codex_launch`), model catalog slugs
  (`codex_model_catalog.py`, `catalog_wire_slug_for_ref`), VS Code/App integration
  (`codex_integration.py`).
- [`launch.py`](../../../src/free_claude_code/harnesses/launch.py) —
  `NativeCheck` / frozen launch *descriptions*: "execution belongs to each caller"
  (CLI launcher, desktop app, or test can execute the same description).
- [`model_policy.py`](../../../src/free_claude_code/harnesses/model_policy.py) —
  shared reasoning-effort menu for FCC-generated client catalogs (`none…max`), so
  every harness exposes the same effort picker.
- [`resources.py`](../../../src/free_claude_code/harnesses/resources.py) — private
  native configuration owned by one launcher-process lifetime (temp config dirs).
- [`integration_cleanup.py`](../../../src/free_claude_code/harnesses/integration_cleanup.py)
  — disconnect-before-uninstall ordering; `config_file.py` — read-modify-write helpers
  for the various agent config formats (TOML via tomlkit, JSON, YAML via ruamel); 
  `dsh_files.py`/`dsh_config.py`/`dsh_desktop_integration.py` (DeepSeek), 
  `vscode_chat_integration.py`, `jetbrains_acp_integration.py` (ACP protocol),
  `antigravity.py`, plus Muse/Aider/Cline/Hermes handled via launchers + their
  `_config.py` siblings in `cli/launchers/`.

**Model naming trick**: agents see FCC's gateway model IDs (`claude-fcc…`, see
`core/gateway_model_ids.py`) in their pickers; the real `provider/model` ref is
reversibly encoded, so routing needs no per-agent mapping tables.

## `messaging/` — Discord & Telegram agents (54 files / ~9k lines)

Run coding tasks from chat apps: each chat thread becomes an agent session with
queued turns, `/commands`, and voice notes.

- **Workflow coordinator** [`workflow.py`](../../../src/free_claude_code/messaging/workflow.py)
  — orchestrates a prompt's life: intake → queue admission → agent execution →
  streaming progress updates → delivery.
- **Intake/queueing** [`turn_intake.py`](../../../src/free_claude_code/messaging/turn_intake.py)
  ("inbound messaging turn intake and queue admission"),
  [`limiter.py`](../../../src/free_claude_code/messaging/limiter.py)
  ("runtime-owned queued delivery for one messaging platform") — per-platform
  serialized delivery so replies post in order.
- **Platform adapters** [`platforms/`](../../../src/free_claude_code/messaging/platforms/):
  `discord.py` / `discord_inbound.py` / `discord_io.py` and `telegram.py` /
  `telegram_inbound.py` / `telegram_io.py` split inbound parsing, platform I/O, and
  the platform session logic; `factory.py` selects by config; `outbox.py` and
  `ports.py` define the transport-neutral interfaces; `voice_flow.py` handles voice
  notes (audio → transcription → prompt).
- **Commands** [`command_dispatcher.py`](../../../src/free_claude_code/messaging/command_dispatcher.py)
  + [`commands.py`](../../../src/free_claude_code/messaging/commands.py) +
  `command_context.py` — parse and dispatch `/stats`, `/stop` (standalone = cancel
  all; reply-scoped = cancel just that request), `/clear` (all or reply-chain).
- **Rendering** [`rendering/`](../../../src/free_claude_code/messaging/rendering/) —
  markdown conversion profiles per platform (`markdown.py`, `markdown_tables.py`,
  `profiles.py`) since Discord/Telegram accept different markdown dialects.
- **Voice** [`voice.py`](../../../src/free_claude_code/messaging/voice.py) +
  `transcription.py` — platform-neutral helpers around the `Transcriber` built in
  bootstrap (NVIDIA NIM Riva ASR or local Whisper; the voice_local extra installs
  torch/transformers/librosa).
- Supporting: `models.py` (message/turn types), `event_parser.py` +
  `cli_event_constants.py` (parsing agent CLI events into chat updates),
  `node_runner.py` / `node_event_pipeline.py` / `managed_protocols.py` (the Node-based
  agent process bridge), `trees.py`/`transcript/` (conversation threading),
  `ui_updates.py` (throttled message edits), `delivery_failures/` (retry/dead-letter
  for outbound messages), `safe_diagnostics.py`, `messaging_import.py` (runtime).

## Design lessons for a rewrite (see also [design-lessons.md](design-lessons.md))

1. **Integrations must be reversible and isolated.** Every harness change is
   described as data (`NativeCheck`, config values), applied by a per-process owner
   (`resources.py`), and undone by `integration_cleanup.py` — users can always get
   their original agent config back.
2. **Describe launches, don't perform them.** Frozen launch descriptions decouple
   "what would run" from "who runs it" (CLI, desktop, tests).
3. **Split platform adapters three ways** (inbound parsing / platform I/O / session
   logic) so adding a third chat platform touches only `platforms/`.
4. **Queue admission is explicit.** Chat threads can outrun an agent; FCC models
   turns as queued, cancelable work (`turn_intake`, reply-scoped `/stop`) instead of
   racing concurrent completions.
