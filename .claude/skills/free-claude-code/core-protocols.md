# Core Protocol Layer (`src/free_claude_code/core/`)

> Largest package: 100 files / ~19k lines. Everything here is **protocol-translation and
> stream mechanics** — no HTTP serving, no provider credentials, no config. This is the
> layer a rewrite should study most closely.

## The central abstraction: `StreamOutput`

[`core/stream_output.py`](../../../src/free_claude_code/core/stream_output.py) — the entire
proxy moves data around as `StreamOutput` packets:

```python
@dataclass(frozen=True, slots=True)
class StreamOutput:
    frames: tuple[str, ...]                      # pre-serialized SSE frames (strings, not objects)
    completed_calls: tuple[CompletedCall, ...]   # source-established evidence of finished tool calls
```

Key design decisions:

1. **Frames are pre-serialized strings.** Providers emit *ready-to-send SSE text*, not
   structured events. The egress layer mostly concatenates and flushes. This keeps the
   hot path allocation-free and makes mid-stream packet splicing (recovery, continuation)
   trivial — you can concatenate two providers' outputs if their `CompletedCall`
   evidence lines up.
2. **`completed_calls` is "source-established completion evidence."** The docstring is
   strict: only the *source* of a stream may decide a tool call is complete; downstream
   serialization events must never be used to decide completion. `call_references()`
   decodes four wire dialects' tool-call shapes (Anthropic `content_block_start`,
   OpenAI Responses `response.output_item.done`, Chat Completions `choices[].delta.tool_calls`,
   Gemini `candidates[].content.parts[].functionCall`) into a uniform
   `CompletedCall(api, path, id, ...)` from `core/stream_recovery.py`.
3. **`completed_output(frames)`** wraps frames whose completion evidence is derivable from
   the frames themselves.

`CompletedCall` (in [`core/stream_recovery.py`](../../../src/free_claude_code/core/stream_recovery.py))
carries `(api: "messages"|"responses"|"chat"|"gemini", path: tuple[int, ...], id, item_id)`.
This one type is the pivot of stream recovery: it lets a replacement provider continue a
response as if its tool calls were always part of the same reply.

## Protocol-neutral failure semantics

[`core/failures.py`](../../../src/free_claude_code/core/failures.py):

- `FailureKind` (StrEnum): `invalid_request`, `context_window_exceeded`, `authentication`,
  `permission`, `rate_limit`, `overloaded`, `timeout`, `upstream`, `unavailable`.
- `ExecutionFailure(Exception)`: dataclass with `kind`, `status_code`, `message`,
  `retryable`, and an optional `stream_context: StreamFailureContext` (evidence of what
  was already emitted when the failure hit). Its `__setattr__` locks the semantic fields
  frozen while still letting Python's exception machinery set `__traceback__`/`__cause__`.
- `find_execution_failure(exc)` walks exception groups to find the first canonical failure.

Every dialect package has an `errors.py` mapping `FailureKind` → that dialect's error
payload + HTTP status (e.g. `anthropic_error_type_for_failure`,
`anthropic_status_for_error_type`). **Failures are classified once, at the source, then
re-serialized per dialect at the edge** — a pattern worth copying.

## Dialect packages

Each dialect package owns: request models, history conversion (into and out of the
dialect), a streaming encoder/emitter, and error payloads.

### `core/anthropic/` (the canonical dialect)

Anthropic Messages is the *lingua franca* internally — the public `/v1/messages` schema
([`models.py`](../../../src/free_claude_code/core/anthropic/models.py)) is what all other
dialects convert to/from. Notable parts:

- `models.py` — Pydantic models for the full Messages surface including server-tool
  blocks (`ContentBlockServerToolUse`, `WebSearchToolResult`, `WebFetchToolResult`),
  thinking blocks, and the token-count request/response pair.
- `conversion.py` (~900 lines) — `AnthropicToOpenAIConverter` converts Anthropic history
  to OpenAI Chat Completions history. Handles the hard cases: ordering tool-use blocks,
  merging consecutive user messages (OpenAI requires alternating roles), images to
  data-URL parts, deferred post-tool blocks, and `ReasoningReplayMode` for whether
  thinking content may be replayed to a provider.
- `native.py` — `build_native_messages_request()` + `validate_messages_json()` for
  *passthrough* mode: when the selected provider is itself Anthropic-compatible, the
  request body is forwarded nearly verbatim (`NativeMessagesRequest`) instead of being
  re-modeled. This preserves thinking signatures and server-tool blocks losslessly.
- `request_serialization.py` — `dump_messages_request()` re-serializes the Pydantic model
  back to wire JSON (used because providers receive JSON, not Pydantic objects).
- `streaming/` — three small classes:
  - `decoder.py` `AnthropicSSEDecoder` — incremental SSE parser (`feed(frame)` → events).
  - `emitter.py` `AnthropicSseEmitter` — builds SSE frames (`format_sse_event`),
    maps OpenAI-style stop reasons to Anthropic ones, and renders terminal error frames.
  - `ledger.py` `AnthropicStreamLedger` — tracks open content blocks (`StreamBlockState`)
    so emitted frames are always balanced (every `content_block_start` gets its stop,
    indexes stay sequential).
- `server_tool_sse.py` — synthesizes Anthropic-shaped SSE for server-side web
  search/fetch tools so *any* provider's web results can be presented to Claude Code as
  native server-tool blocks (see `core/web_tools.py` for the shared result types).
- `tool_calls.py`, `tool_results.py`, `content.py`, `image_sources.py`, `thinking.py`,
  `tokens.py`, `usage.py` — block-level helpers.

### `core/chat_completions/`

OpenAI Chat Completions dialect: `request.py` (model), `response.py`,
`messages_stream.py` (Anthropic→CC stream encoding), `responses_stream.py`
(Responses→CC stream conversion), `tool_calls.py`. Smallest dialect — mostly a target
for `AnthropicToOpenAIConverter`.

### `core/openai_responses/`

The OpenAI Responses API dialect (stateful item-based protocol) — 17 files:
`models.py`, `events.py` (event constants), `items.py` + `ids.py` (item identity),
`messages_stream.py` / `provider_stream.py` (both directions of stream conversion),
`tool_adaptation.py` / `tools.py` / `tool_search.py` / `tool_calls.py`,
`chat_request.py` / `messages_request.py` (building provider input from either public
dialect), `native.py` (native passthrough), `reasoning.py`, `tokens.py`.
`is_client_call(item)` (exported at package level) decides which output items are
client-addressable tool calls — used by `call_references()`.

### `core/gemini/`

Gemini `generateContent` dialect: `models.py`, `request.py`/`response.py`,
`native_request.py`, `history.py`, `messages_stream.py`/`responses_stream.py`,
`schema.py` (JSON-Schema → Gemini Schema conversion), `replay.py`,
`web_search_replay.py`, `tokens.py`. Gemini candidate indexing quirk (candidate 0 may
serialize as `0.0` float) is handled in `StreamOutput.call_references`.

## Cross-cutting core modules

| Module | Purpose |
| --- | --- |
| [`history_replay.py`](../../../src/free_claude_code/core/history_replay.py) (1336 L) | Request-local projection of reasoning/tool history *retained by the native harness* (Claude Code) so a mid-stream replacement provider can be given the conversation prefix. Encoded replay blobs (`encode_replay`/`decode_replay`, plus Gemini variants) are passed in-band. |
| [`continuation_request.py`](../../../src/free_claude_code/core/continuation_request.py) | Converts the *delivered* native suffix into a continuation request without rewriting the client conversation. |
| [`continuation_overlap.py`](../../../src/free_claude_code/core/continuation_overlap.py) (490 L) | Removes one logical replay prefix while preserving source parts/events — i.e. deduplicates the text/thinking/tool-call overlap between what the dead provider emitted and what the replacement will re-emit. |
| [`continuation_stream.py`](../../../src/free_claude_code/core/continuation_stream.py) | Maps continuation events into the *existing public response lifecycle* — the client never sees a new message; the replacement provider's frames continue the old one. |
| [`replay_finalization.py`](../../../src/free_claude_code/core/replay_finalization.py) | Seals continuation replay against output *actually released to the client* (bounds the overlap by delivered evidence, not by attempt history). |
| [`delivered_response.py`](../../../src/free_claude_code/core/delivered_response.py) (697 L) | Bounded, request-local record of what was already sent downstream — the evidence base for all mid-stream surgery. |
| [`stream_delivery.py`](../../../src/free_claude_code/core/stream_delivery.py) | `StreamDeliveryState`: attempt transitions + immutable public-delivery evidence, wire-format independent. |
| [`stream_recovery.py`](../../../src/free_claude_code/core/stream_recovery.py) | `StreamFailureContext` + `CompletedCall`: the portable recovery evidence shared by provider, routing, and public delivery layers. |
| [`reasoning.py`](../../../src/free_claude_code/core/reasoning.py) | `ReasoningControl` (client/default/off/…), `ReasoningCapability`, `ReasoningEffort` (with `budget_tokens()` mapping effort → token budget), and `ReasoningPolicy` — the single object every provider consults to decide whether/how to request reasoning. Factories: `provider_default()`, `off()`, `prefer_off()`, `on(...)`. |
| [`rate_limit.py`](../../../src/free_claude_code/core/rate_limit.py) | `StrictSlidingWindowLimiter` — async sliding-window request limiter; used as an async context manager around provider calls. |
| [`tool_call_buffer.py`](../../../src/free_claude_code/core/tool_call_buffer.py) | `OrderedToolCallBuffer[T]` + `RetentionBudget` — memory-bounded reassembly of streamed tool-call argument deltas, keyed and ordered, with `ToolBufferLimitError` when the budget is exceeded. |
| [`token_estimation.py`](../../../src/free_claude_code/core/token_estimation.py) | tiktoken-based text/image token estimation with a bundled `cl100k_base.tiktoken` in `core/data/` (works offline; graceful fallback if tiktoken unavailable). |
| [`gateway_model_ids.py`](../../../src/free_claude_code/core/gateway_model_ids.py) | Reversible encoding of real `provider/model` refs into gateway model IDs that look like Claude models (`claude-fcc…`, `claude-3-freecc-no-thinking…`) — exploits Claude Code's client-side heuristic that `claude-3-*` models don't support thinking. |
| [`openai_tool_names.py`](../../../src/free_claude_code/core/openai_tool_names.py) | Reversible tool-name mangling for OpenAI boundaries (charset restrictions). |
| [`tool_schema_patterns.py`](../../../src/free_claude_code/core/tool_schema_patterns.py) | Portable Unicode exclusions (Cc/Cf/Zl/Zp) for tool parameter JSON-Schemas — some providers reject control chars in schemas. |
| [`diagnostics.py`](../../../src/free_claude_code/core/diagnostics.py) | Credential-safe exception messages/tracebacks (redaction + 16 KiB display cap). |
| [`trace.py`](../../../src/free_claude_code/core/trace.py) | Structured DEBUG traces via Loguru `extra.trace_payload`; prompts logged verbatim except under credential keys; extracts `claude_session_id` from headers. |
| [`async_rwlock.py`](../../../src/free_claude_code/core/async_rwlock.py) | Read-preferring async RW lock with queued-writer preference. |
| [`async_tasks.py`](../../../src/free_claude_code/core/async_tasks.py) | `run_sync_owned[T]()` — runs sync work in a thread but *retains ownership through caller cancellation* (drains the worker before propagating cancel; never abandons a thread). |
| [`async_iterators.py`](../../../src/free_claude_code/core/async_iterators.py) | Lifecycle helpers for composed async iterators (safe `aclose`). |
| [`interprocess_lock.py`](../../../src/free_claude_code/core/interprocess_lock.py) | Cross-platform advisory file lock (msvcrt on Windows, fcntl elsewhere). |
| [`request_outcomes.py`](../../../src/free_claude_code/core/request_outcomes.py) | `RequestOutcome`: mutable per-request diagnostic fields shared between routing and HTTP delivery/cleanup tasks. |
| [`web_tools.py`](../../../src/free_claude_code/core/web_tools.py) | Shared frozen dataclasses (`WebSearchResult`…) used by both application operations and wire formatters. |
| [`json_types.py`](../../../src/free_claude_code/core/json_types.py) | Safe accessors for loosely-typed JSON (`json_object`, `json_index`, `optional_string`). |
| `version.py` | Package version with source-checkout fallback (`0+unknown`). |

## Design lessons for a rewrite (see also [design-lessons.md](design-lessons.md))

1. **Pick one internal lingua franca + evidence type.** Anthropic Messages as the
   canonical model and `CompletedCall` as completion evidence lets four dialects, N
   providers, and mid-stream failover compose without combinatorial conversion code.
2. **Classify failures once, at the source.** `FailureKind`/`retryable` is decided where
   the error happens; wire-specific serialization is a pure function at the edge.
3. **Streams as pre-serialized frames + completion evidence** makes stream splicing,
   continuation, and recovery nearly mechanical.
4. **Bounded evidence, not full logs**: `delivered_response`/`stream_delivery` keep only
   what recovery needs, request-locally — no global state, nothing to leak between
   requests.
5. **Async primitives with ownership semantics** (`run_sync_owned`, RW lock, iterator
   close helpers) eliminate whole classes of cancellation bugs.
