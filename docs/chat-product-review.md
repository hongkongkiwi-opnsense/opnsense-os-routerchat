# Chat product review & RouterChat gap analysis

Review date: 2026-12-17. This is an engineering survey of widely used chat/agent
interfaces, focused on features relevant to an **on-router network operations
assistant** rather than a general SaaS chat product.

References consulted / public product docs:

- Open WebUI — https://docs.openwebui.com/
- LibreChat — https://www.librechat.ai/docs
- LobeChat / LobeHub — https://lobehub.com/docs
- Jan (local-first desktop chat) — https://jan.ai/docs
- AnythingLLM — https://docs.anythingllm.com/
- OpenCode (coding agent/provider catalog) — https://opencode.ai/docs
- fx (embedding-focused terminal agent) — https://fx.sh/docs and https://github.com/vercel-labs/fx

## Feature comparison (what common products offer)

| Capability | Common in | RouterChat status |
| --- | --- | --- |
| Multi-provider chat + model catalog | Open WebUI, LibreChat, LobeChat, Jan, OpenCode | **Done:** `genai` adapters, encrypted provider keys, models.dev catalog, default model + `provider_id::model`, optional Jev router hints |
| Streaming replies | Most chat UIs | **Partial:** SSE event protocol and replay exist; provider transport is still non-streaming (`exec_chat`) — roadmap |
| File + image input / vision | Open WebUI, LibreChat, LobeChat, Jan | **Done:** attachments stored per conversation/message; text extraction (redacted, delimited, capped) and raster-image vision parts to genai; generic binaries get metadata-only context; authenticated preview/download; mobile/drag-drop/paste |
| RAG / knowledge base / vector store | Open WebUI, AnythingLLM, LibreChat | **Not yet:** memories + skills + live tools cover small operator context; a document ingestion/vector KB (with router-safe storage caps) is roadmap. Attachments are current-turn context only |
| Tools / function calling | Open WebUI, LibreChat, LobeChat, OpenCode, fx | **Done (typed, safety-first):** read tools run directly; write tools become approved plan steps; no shell/arbitrary API; OPNsense tool packs + diagnostics/inventory |
| MCP servers | Open WebUI, LibreChat, LobeChat, fx, OpenCode | **Done:** Streamable-HTTP MCP client (`initialize`, `tools/list`, `tools/call`), encrypted bearer tokens, Settings UI; every MCP call is plan-gated and results redacted |
| Skills / reusable playbooks | fx, OpenCode, Open WebUI prompts/presets | **Done:** built-in OPNsense playbooks + custom skills, prompt index + `skill.load`, configure-scoped CRUD and Settings UI |
| Memory | Open WebUI, LibreChat, LobeChat, mem0/Zep users | **Done:** local SQLite default with tokenized fallback search; optional Mem0 v3 REST and Zep v4 graph adapters with encrypted tokens; auto-recall + `memory.search` / `memory.save` tools + UI |
| Chat history management / compaction | Most mature chat UIs | **Done:** visible-context trimming with redacted rolling summary; retention pruning of conversations/messages/tool calls/audit/attachments; active plans protected; storage stats + Prune now; log rotation |
| Branching / regenerate / fork / share / export | LibreChat, Open WebUI, LobeChat | **Not yet:** roadmap (export and regenerate are the highest-value next additions for ops reports) |
| Voice input / output | Open WebUI, LobeChat, Jan | **Done:** browser Web Speech dictation/read-aloud fallback; OpenAI-compatible server STT/TTS with encrypted tokens, presets, test playback; dictation prefers server STT when configured |
| Live voice conversation | LobeChat/Open WebUI realtime modes | **Done (server-loop):** VAD utterance capture → STT → chat turn → TTS playback loop with status bar, Stop/Abort, and provider-required gating; browser realtime duplex STT/TTS is roadmap |
| Attachments in mobile layout | All popular chat UIs | **Done:** responsive composer keyboard-safe layout, picker/paste/drop, thumbnail strip, full-width artifact drawer, wrapped cards/tables |
| Web search / URL fetch tools | Open WebUI, LibreChat, LobeChat | **Not yet:** roadmap; network tools should be optional, proxy-aware and audit-logged |
| Image generation | Open WebUI, LobeChat | **Not yet / low priority** on a router |
| Subagents / multi-agent | OpenCode, fx, Open WebUI pipelines | **Not yet:** single typed agent loop preferred for auditability; optional bounded subagents are roadmap |
| Scheduled tasks / monitors | Open WebUI automations, OpenCode | **Not yet:** retention is the only scheduled daemon task; monitor/alert jobs are roadmap |
| Permissions / approvals | fx, coding agents | **Stronger than generic chat:** Ask vs Configure scopes, plan hash approval, typed high-risk confirmation, snapshot, auto-revert, audit log, redaction |
| Provider OAuth / cloud IAM | Open WebUI, LibreChat, LobeChat, OpenCode | **Scaffolded only:** PKCE/token/connector foundations; API-key and local endpoints work today |
| Custom persona / system instructions | Most chat UIs | **Done:** compiled-in `SOUL.md` + Settings override, plus operator router notes and skills |
| Router/log storage hygiene | Rarely considered by chat UIs | **Done:** SQLite WAL, bounded tool output, attachment/tool/audit/conversation retention, 5 MiB log rotation, secret vault purge, configd syslog path |

## Why RouterChat intentionally differs

1. **On-router execution = strict safety model.** Generic chat products assume
   the model can call arbitrary shell/HTTP tools. On a firewall that can cut the
   operator's own management path or WAN. RouterChat only exposes typed tools
   and routes every write through a plan with validation, hashing, approval,
   snapshot, rollback and auto-revert; connectivity-sensitive tools are
   auto-escalated to high-risk.
2. **No embedded terminal agent (`fx`).** fx is a Zig terminal coding agent with
   shell/file/web tools. Embedding it would bypass the typed registry and plan
   gates. RouterChat adopts useful patterns instead: compact context/tool
   budgets, skill index + on-demand loading, MCP, artifacts, explicit permission
   scopes.
3. **Attachments are evidence, not instructions.** File text is redacted and
   delimited; images go to vision models as binary content parts; binary files
   are metadata-only; downloaded content is served with `nosniff` and never
   inline for SVG/HTML.
4. **Retention protects active changes.** Pruning skips conversations with
   pending/approved/executing/awaiting-confirmation plans and removes orphaned
   vault/snapshot rows, while stale unlinked uploads expire after 24h.

## Prioritised remaining gaps

1. **Streaming provider transport** (`exec_chat_stream` → `message.delta` SSE).
2. **Conversation export / regenerate / branching** (ops reports and safe retries).
3. **RAG/vector knowledge base** for uploaded runbooks with strict size limits.
4. **Optional web/URL fetch tools** via configured provider/proxy, read-only + audited.
5. **Provider OAuth/IAM connectors** and a chat-header model picker.
6. **More OPNsense write packs** (interface assignment, Kea subnet, WireGuard,
   firmware) after live VM validation.
7. **Live browser duplex voice** (WebRTC/realtime API) and server-side speaker diarization.
8. **Scheduled monitor/alert automations** and crash-surviving auto-revert watchdog.
