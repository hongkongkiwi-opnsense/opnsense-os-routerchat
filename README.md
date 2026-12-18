<div align="center">

# os-routerchat

**On-router ChatOps assistant for OPNsense: inspect, explain and change firewall configuration through reviewed, reversible plans.**

<p>
  <a href="https://github.com/hongkongkiwi-selfhosted/opnsense-os-routerchat/actions/workflows/ci.yml"><img src="https://github.com/hongkongkiwi-selfhosted/opnsense-os-routerchat/actions/workflows/ci.yml/badge.svg" alt="CI Status" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-BSD--2--Clause-blue.svg" alt="License: BSD-2-Clause" /></a>
  <img src="https://img.shields.io/badge/status-v0.2.1-blue.svg" alt="Status: v0.2.1" />
  <img src="https://img.shields.io/badge/OPNsense-25%20%2F%2026-D94F00.svg" alt="OPNsense 25 / 26" />
  <img src="https://img.shields.io/badge/FreeBSD-14%20%2F%2015%20amd64-AB2B28.svg" alt="FreeBSD 14 / 15 amd64" />
  <img src="https://img.shields.io/badge/Rust%20daemon-pure%20Rust%20%2B%20ring-000000.svg" alt="Rust daemon" />
</p>

<p>
  <a href="#what-it-does">What it does</a> ·
  <a href="#architecture">Architecture</a> ·
  <a href="#opnsense-knowledge-and-inventory">OPNsense knowledge</a> ·
  <a href="#token-savers-default-on">Token savers</a> ·
  <a href="#proxy-support">Proxy</a> ·
  <a href="#providers">Providers</a> ·
  <a href="#safety-model">Safety model</a> ·
  <a href="#ui">UI</a> ·
  <a href="#install">Install</a> ·
  <a href="#development">Development</a> ·
  <a href="#roadmap">Roadmap</a>
</p>

</div>

---

## What it does

RouterChat puts a chat interface on the OPNsense firewall itself. An operator can ask about the live router, troubleshoot from real state, or describe a change — a guest VLAN, firewall rule, alias, DHCP reservation, Unbound override, port forward, static route, WireGuard inspection, diagnostics or firmware check — and receive a **structured, reviewed plan** instead of silent mutations.

- **Ask mode (read-only):** live projection of OPNsense state through typed tools, including a compact installed-plugin inventory, diagnostics and a broad read-only pack across firewall, interfaces, DNS, DHCP, routing, WireGuard and NAT.
- **Configure mode:** write tools never execute during planning. They become plan steps with previews, risk tiers, validation, a SHA-256 approval hash, a pre-change snapshot, sequential execution and rollback.
- **High-risk changes** require typed confirmation and arm an auto-revert timer: unless the operator clicks **Keep changes**, the previous configuration is restored automatically.
- **Rich output:** sanitized markdown, code blocks, inline Mermaid diagrams and a typed `artifact.create` tool for Mermaid diagrams, topology maps, ECharts charts, metrics cards, tables, unified diffs and markdown reports. New visual artifacts open automatically and stay available in an artifact strip.
- **Rich input:** image + file attachments via picker, drag/drop or paste (text files are extracted, redacted and delimited; raster images go to vision models; stored per conversation with size caps and retention); server-backed or browser dictation; multiline commands.
- **Multiple LLM providers:** API-key and local endpoints through `genai` (26+ adapters), cached `models.dev` catalog, optional TypeSafe **Jev** fast decisions (`/v1/systemone`), and outbound HTTP(S) proxy support for provider/catalog/Jev/MCP/memory/audio requests.
- **Extensions:** Streamable-HTTP **MCP servers** (encrypted tokens, discovered tools, plan-gated calls), built-in + custom **skills/playbooks** loaded on demand, and **memory** with local SQLite default plus optional Mem0/Zep adapters and `memory.search`/`memory.save` tools.
- **Voice & Live mode:** browser Web Speech fallback, OpenAI-compatible server **STT/TTS** with encrypted tokens and presets (OpenAI, Groq, local whisper.cpp/Kokoro), and a separate **Live voice** loop (VAD capture → STT → chat turn → TTS playback) available once STT/TTS providers are configured.
- **Router-safe operations:** connectivity-sensitive writes (filter apply, rule toggle/delete, WAN/broad/block rules, NAT forwards, static routes, wildcard DNS) auto-escalate to high-risk (typed confirmation + auto-revert); `SOUL.md` and the OPNsense prompt enforce management-path self-preservation; retention prunes conversations/messages/tool calls/audit/attachments while protecting active plans and rotates logs at 5 MiB.
- **Mobile & responsive:** dynamic viewport sizing, safe-area insets, touch-sized controls, wrapped toolbars/plans/cards, full-width artifact drawer, non-zooming mobile inputs and stacked settings forms.
- **Token savers, default on:** Antigravity-style caveman reply modes, compact tool-result budgets with artifact recovery, RTK-style JSON compaction, bounded conversation history with redacted compaction summary, and `/caveman` slash commands.

> **Status:** v0.2.1 is a capable vertical slice and usable daily for inspection, diagnostics and reviewed changes across the implemented packs. It is **not yet** a complete replacement for every OPNsense feature: interface-assignment/DHCP-subnet/WLAN write flows, UniFi/Omada controller adapters, streaming provider transport, OAuth/IAM connectors, vector RAG knowledge base and crash-surviving auto-revert are tracked in the [roadmap](#roadmap). See [`docs/chat-product-review.md`](docs/chat-product-review.md) for the competitive feature review. OPNsense backup/revert and several endpoints are verified against core/plugin source but still need live firewall-VM validation before relying on them for management-plane rollback.

## Attachments, extensions & memory

- **Attachments** — migration/store/API in `daemon/src/attachments.rs`; `POST /api/v1/conversations/{id}/attachments` (base64 JSON, ask scope + configure on configure chats), `GET /api/v1/attachments/{id}` (authenticated, `nosniff`, inline only for raster images/plain text; SVG/HTML forced to attachment/octet-stream), metadata in conversation detail, cleanup via retention/cascade. UI composer has picker/drag/drop/paste, thumbnails/chips, remove and size validation; messages render thumbnail/file chips.
- **MCP servers** — `daemon/src/mcp.rs` speaks JSON-RPC 2.0 over Streamable HTTP (`initialize`, `notifications/initialized`, `tools/list`, `tools/call`; JSON or SSE responses), with optional bearer token encrypted in the vault. Settings UI adds/removes/tests servers. Model uses `mcp.list_tools` (read) and `mcp.call_tool` (plan-gated write executed only by PlanEngine after approval; results redacted).
- **Skills/playbooks** — built-in OPNsense playbooks (`guest-vlan-wifi`, `firewall-review`, `port-forward`, `dns-override`, `wireguard-audit`, `change-safety`) plus custom skills managed in Settings (`/skills` configure-scoped CRUD). Prompt includes a skill index; model calls `skill.load` on demand.
- **Memory** — local SQLite is the default (no external calls; tokenized LIKE fallback when remote is down). Optional **Mem0** (`/v3/memories/add|search`, `Token` auth) and **Zep** v4 graph (`/api/v4/graphs/{graph_uuid}/episodes` and `/search/episodes`, `Api-Key` auth) adapters encrypt tokens; remote failures fall back to local cached memory. Auto-recall injects top-K memories into the prompt; `memory.search` / `memory.save` tools and Settings UI (provider, user/graph id, base URL, token, test search, local list/delete) are included. Use a Zep graph UUID for `user_id` when selecting Zep.

## Voice, STT/TTS & Live mode

- **Server providers** (`daemon/src/audio.rs`, Settings → Server STT & TTS): OpenAI-compatible `/audio/transcriptions` multipart and `/audio/speech` JSON endpoints with proxies/no_proxy, encrypted per-provider tokens, presets for OpenAI, Groq Whisper, local whisper.cpp, and local Kokoro/OpenAI-compatible TTS, configurable model/voice/format/speed, response caps and test TTS playback.
- **Endpoints:** `GET/PUT /api/v1/audio/config` (configure), `GET /api/v1/audio/status` (ask availability flags), `POST /api/v1/audio/stt` (base64 recording → text), `POST /api/v1/audio/tts` (text → audio bytes; `nosniff`, no-store).
- **Dictation & read-aloud:** Composer prefers server STT when enabled (MediaRecorder + energy VAD, ~12s wait/20s max utterance) and falls back to browser Web Speech; read-aloud prefers server TTS and falls back to `speechSynthesis`.
- **Live mode:** separate chat-header **Live** control runs a loop: capture one utterance with VAD → server STT → send chat turn → wait for `message_completed`/`turn_completed` → server TTS playback → repeat. Shows status (`Listening/Transcribing/Thinking/Speaking`), Stop/Abort (stops mic + audio), and requires both STT and TTS enabled in Settings (else actionable toast). Browser realtime duplex is roadmap.

## Architecture

```
Browser (SvelteKit SPA embedded full-screen by /ui/routerchat/)
   │  OPNsense session -> short-lived scoped bearer token (ask / configure)
   ▼
OPNsense lighttpd (existing TLS, no extra LAN port — reverse-proxies SPA + API)
   ├─ /ui/routerchat/*      → PHP IndexController (ACL + token mint via configd)
   ├─ /api/routerchat/*     → PHP MVC API (session refresh, plugin settings)
   ├─ /routerchat/*         → SPA assets
   └─ /routerchat-api/*     → loopback proxy to 127.0.0.1:8610 (SSE streaming on)
                                    │
                         routerchatd (Rust, tokio/axum; runs as `routerchat`)
                           ├─ Agent loop: genai providers + Jev advisory hint + optional proxy
                           ├─ System prompt: OPNsense knowledge brief + playbooks + token-saver style
                           ├─ Typed tool registry → reads run; writes become plan steps only
                           ├─ Plan engine: validate → hash → approve → snapshot → execute → verify → rollback
                           ├─ Token savers: caveman prompt, RTK-style JSON elision, bounded history
                           ├─ Encrypted SQLite store: chats, plans, audit, artifacts, provider keys, settings
                           ├─ OPNsense API client (direct loopback HTTPS, API key/secret, redaction)
                           └─ SSE event hub (replay buffer, Last-Event-ID, heartbeats)
                                    │
                                    ▼
                         OPNsense API (/api/...) + config backup/revert
```

### Why these choices

- **Rust backend + SvelteKit static SPA.** Rust owns all safety-critical logic; Svelte gives a first-class chat/diagram/diff/widget/voice experience. The SPA is built to static files, shipped in the plugin, and served by `routerchatd`.
- **`genai` 0.7 for LLM transport.** One API across OpenAI, Anthropic, Gemini, Ollama, Groq, xAI, DeepSeek, Mistral, OpenRouter, Vertex, Bedrock, Copilot and more. The agent loop stays in `routerchatd` because approval capture, plan hashing and audit are safety-critical.
- **Own thin OPNsense client on `reqwest` + `rustls`/ring.** No OpenSSL, no aws-lc-rs, no cmake; easy FreeBSD cross-compile. Endpoints are selected only by the typed tool registry, never by the model.
- **OPNsense plugin conventions.** Standard MVC controllers, model mount `//OPNsense/RouterChat`, ACLs, menu, configd actions, Jinja templates, rc.d service and a FreeBSD `pkg` release.
- **Non-root daemon.** `rc.d` exports root-only secrets from `/etc/rc.conf.d/routerchat` and starts `routerchatd` with `daemon(8) -u routerchat`. The daemon config file contains no secrets or proxy URLs.

### Tool harness: own Rust harness, not embedded `fx`

The execution harness is our own Rust tool registry + plan engine. We deliberately did **not** embed [`vercel-labs/fx`](https://github.com/vercel-labs/fx): fx is a Zig terminal coding agent with shell, file-edit and web tools designed for developer workspaces. On a firewall, arbitrary shell/file execution would bypass the typed-endpoint registry, plan hashing, snapshots, redaction and approval gates. Specific things we borrowed from fx (and similar agents such as OpenCode) without taking its runtime:

- compact context/tool-output budgets and explicit compaction;
- skills/playbooks as prompt guidance (static OPNsense playbooks today; a dynamic skill loader is roadmap);
- model catalog + provider selection patterns;
- structured artifacts and permission/approval modes.

Execution happens through **typed Rust tool implementations** that map to fixed OPNsense REST endpoints selected by tool name. Read tools execute in Ask mode; write tools are captured as `DraftStep`s and only executed by `PlanEngine::approve_and_execute`. If an external capability is added later, MCP tools behind the same approval/risk layer are the preferred extension path rather than embedding a shell agent.

### Files and paths

| Item | Location |
| --- | --- |
| Package / plugin | `os-routerchat` (`PLUGIN_NAME=routerchat`) |
| Menu | **Services → RouterChat** (`/ui/routerchat/`) |
| PHP namespace | `OPNsense\RouterChat`; model mount `//OPNsense/RouterChat` |
| ACL privileges | `page-services-routerchat` (ask/read), `page-services-routerchat-configure` (configure/settings) |
| configd service | `routerchat <mint_token\|ctl_status\|reload_service>` |
| Daemon | `/usr/local/opnsense/scripts/OPNsense/RouterChat/routerchatd` (user `routerchat`) |
| Helper | `/usr/local/opnsense/scripts/OPNsense/RouterChat/routerchat-ctl.py` |
| Config (no secrets) | `/usr/local/etc/routerchat/config.toml` |
| Secrets + proxy (0600, root) | `/etc/rc.conf.d/routerchat` → exported as `ROUTERCHAT_OPNSENSE_*` and `ROUTERCHAT_PROXY` |
| State | `/var/db/routerchat/` (SQLite + master/token keys; 0700 `routerchat`) |
| SPA | `/usr/local/share/routerchat/web/` |
| Loopback API | `127.0.0.1:8610` (proxied by lighttpd; not exposed on LAN) |
| Internal mint socket | `/var/run/routerchat/routerchat-internal.sock` (0600; root/configd only) |
| Reverse-proxy include | `/usr/local/etc/lighttpd_webgui/conf.d/90-routerchat.conf` |

## OPNsense knowledge and inventory

The agent gets a stable OPNsense knowledge brief plus live state through tools. The brief (kept in `daemon/src/agent/knowledge.rs`) covers:

- OPNsense MVC/API conventions (`/api/<module>/<controller>/<action>`, Basic API key auth, configd/config.xml), interface identifiers vs device names, VLANs and 802.1Q;
- firewall filter/alias/NAT concepts and filter reload, Kea vs legacy ISC DHCP and lease endpoints, Unbound host overrides, static routes/gateways, WireGuard key hygiene, firmware/plugin inventory and diagnostics;
- safety/workflow rules: read first, ask for missing values instead of guessing, never invent UUIDs/endpoints, never print private keys/PSKs, and explain capability gaps when no typed tool exists;
- playbook guidance for guest VLAN/WiFi, firewall rules, port forwards, DNS overrides, static routes and WireGuard;
- the `artifact.create` schema so the model chooses the right visual for real data.

**Installed-software awareness:** `system.inventory` calls `core/firmware/info` and `core/system/status` and returns a compact summary — product/version, installed and configured `os-*` plugins (names, versions, comments, tier), package counts, recent changelog versions and system status — instead of dumping hundreds of package rows. The model is instructed to call it early when plugin availability matters. The static knowledge is **not** a substitute for that live check.

## Token savers (default on)

Inspired by the local Antigravity setup, RouterChat ships token savers enabled by default. Configure them in **Settings → Token savers** or with `/caveman` in a conversation. Settings are stored in the daemon settings table key `token_savers` and read at the start of each turn.

| Savers | Default | Behavior |
| --- | --- | --- |
| **Caveman reply style** | `lite` | Modes `off`, `lite`, `full`, `ultra` (Antigravity wording adapted). Security warnings, irreversible/high-risk actions, approval steps, questions and docs always stay plain full sentences. `/caveman status|off|lite|full|ultra` switches it without a model call. |
| **Compact tool results** | on | Caps tool output at `8000` chars (configurable 1.5k–60k) and stores the full redacted result as a JSON artifact; the model sees a preview. |
| **RTK-style compaction** | on | In-process structural compaction: recursively drops null object fields and sends compact JSON to the model. The `rtk` shell filter itself is for terminal command output; RouterChat has no shell, so this is the equivalent for API tools (dev tooling can still prefix shell commands with `rtk`). |
| **History compaction** | on | Keeps the newest messages within `120000` chars / `24` messages (configurable). Storage is untouched; trimmed turns produce a bounded, redacted summary injected into the next prompt for continuity. If compaction is turned off, never trims. |
| **Reminder** | — | The caveman style block is injected with the system prompt each turn (no separate reminder turns). |

`pxpipe` (rendering files as PNG pages for vision models) is intentionally not included: RouterChat doesn't read project files into the model and uses structured JSON tool results instead.

## Proxy support

Three layers are covered:

1. **Reverse proxy to the daemon:** OPNsense's existing lighttpd proxies `/routerchat/` (SPA) and `/routerchat-api/` (API + SSE with `stream-response-body = 2`) to loopback `127.0.0.1:8610`; no new LAN port is opened.
2. **Outbound HTTP(S) proxy for external model traffic:** set **Settings → OPNsense connection → Outbound HTTP proxy** (stored in `config.xml`, rendered into root-only `rc.conf.d`, exported as `ROUTERCHAT_PROXY`). It applies to LLM provider calls, `models.dev` catalog refresh and Jev requests. `localhost`, `127.0.0.1` and `::1` are always bypassed so local Ollama/gateway providers work; the OPNsense API client stays direct and never uses this proxy. Env fallbacks: `ROUTERCHAT_PROXY`, then `HTTPS_PROXY`/`HTTP_PROXY`/`ALL_PROXY`; `ROUTERCHAT_NO_PROXY`/`NO_PROXY` are honoured in addition to loopback exclusions. A provider's `config.proxy` backend setting overrides the global proxy for that provider.
3. **Provider/gateway routing:** set a provider `base_url` to an OpenAI-compatible gateway (LiteLLM, OpenRouter, local proxy, Ollama, vLLM) for upstream routing.

The daemon config file (`config.toml`) remains secret-free; proxy URLs can contain credentials, so they live in the 0600 `rc.conf.d` path.

## Providers

Providers are configured in **Settings → LLM providers** and stored encrypted (ChaCha20-Poly1305) in SQLite; API keys are write-only and never returned to the browser or sent to the model.

Supported today through `genai`:

- **Cloud API keys / OpenAI-compatible gateways:** OpenAI, Anthropic, Google Gemini, xAI, DeepSeek, Groq, Mistral, OpenRouter, Together, Fireworks, Cohere, Nebius, Alibaba/Qwen, Moonshot/Kimi, Z.ai, MiniMax, LiteLLM, any custom OpenAI-compatible endpoint (use the `openai` adapter with a base URL).
- **Local:** Ollama, LM Studio, vLLM (OpenAI-compatible base URL, auth `none`).
- **Catalog:** cached `https://models.dev/api.json` with search by provider/model, context, output, tool/vision/reasoning flags and price. Refresh is on demand.
- **Defaults:** each provider stores a `default_model`; conversations can override with `provider_id::model`.

Scaffolded / pending:

- **Cloud IAM:** Bedrock SigV4, Vertex ADC, Azure Entra. The provider UI rejects unimplemented auth modes instead of silently failing; `genai` adapters are available for a later connector layer.
- **Subscription OAuth:** PKCE/device-flow foundations, encrypted token-store schema and a connector registry exist in `providers/oauth.rs`, but provider-specific flows (GitHub Copilot device flow, ChatGPT/Claude PKCE) are not wired to buttons yet. On a headless router, device-code flows are preferred; loopback PKCE needs a tunnel or router callback route.

### Jev fast decisions (optional)

RouterChat can call TypeSafe's System One API (`POST <base>/v1/systemone`, model `jev-latest`, API-key Bearer auth) as an **optional advisory layer**:

- **Pre-router hint:** classifies `is_config_change`, `needs_clarification` and prompt-injection suspicion to enrich the system prompt; the Jev client is resolved fresh each turn so provider changes in Settings apply without restarting. If Jev is disabled, times out (default 2s) or errors, the turn continues without a hint.
- **Settings test:** evaluate a `noul` (yes/no) question against a state snippet and show calibrated probability + latency.
- Jev never executes tools, approves plans or makes safety decisions; risk tiers, approval and validation are enforced in Rust.

Configure it under **Settings → Jev fast decisions** (transport `jev`, API key encrypted, base URL/model configurable).

## Safety model

1. **Two modes.** Ask exposes read tools plus `artifact.create`. Configure exposes write tools, but every write call is captured as a proposed step — **never executed**.
2. **Plan lifecycle.** Steps are validated (argument constraints, duplicate aliases/VLAN tags, secret-placeholder validity, risk floor) → plan risk = max step risk → SHA-256 hash over tool names + canonical args → approval binds that hash → snapshot → sequential execution → verification-friendly results → audit → rollback retained.
3. **High-risk protection.** High-risk steps require typing the firewall hostname (`/api/v1/system/confirmation`), arm an auto-revert timer (default 120s), and stay in `awaiting_confirmation` until the operator clicks **Keep changes**. High-risk is automatic for connectivity-sensitive writes (filter apply, rule toggle/delete, broad/WAN/block rules, NAT forwards, static routes, wildcard DNS) regardless of registry defaults. `keep_plan` and the auto-revert timer serialize on the plan write lock so a timer can't roll back a just-kept plan. Missing confirmation triggers rollback to the snapshot. Connectivity-sensitive operations are blocked in Ask mode; router self-preservation rules require inspecting management/anti-lockout paths first and never cutting the operator's path without warning. **SOUL.md** (compiled in, override via Settings → Soul & system instructions) and the OPNsense knowledge brief encode these rules.
4. **Stale/failed-plan protection.** Approval checks the stored plan hash, execution takes a snapshot before the first write; if the snapshot fails, no write runs and per-plan secrets are purged; a failed step stops the plan and leaves rollback available. Snapshot/execution errors are redacted before storage, audit or SSE.
5. **Secret placeholders.** Tool arguments may contain `{"$secret":{"key":"…","label":"…"}}`. The UI collects values in password fields, the daemon encrypts them in a temporary vault, and substitutes them only at execution. Values never enter chat history, model context or audit summaries; they are purged after execution (and on snapshot failure).
6. **Redaction.** Tool results and free text are scrubbed of passwords, secrets, tokens, PSKs, WireGuard `privkey`/`psk`, private keys, PEM blocks, Basic/Bearer credentials and quoted key/value secrets before reaching the model, logs or audit summaries. Raw `config.xml` is never exposed.
7. **Scoped tokens.** PHP mints short-lived HMAC-SHA256 tokens over the internal socket; subject and scope are derived from the OPNsense session’s ACL privileges, not from browser input. The SPA refreshes them proactively; a routine token refresh does not tear down an active SSE stream. Tokens are never put in URLs.
8. **Non-root daemon + least privilege.** `routerchatd` runs as `routerchat`; OPNsense API credentials and outbound proxy URL come from root-only `rc.conf.d` env vars; the OPNsense API key should belong to a dedicated local user with only the ACLs you want the assistant to use.
9. **No shell tool.** The model can only call typed tools mapped to explicit OPNsense endpoints. There is no generic `configctl`, shell or arbitrary HTTP tool.
10. **Audit log + error persistence.** Durable Activity view records reads, proposals, approvals, executions, failures, rollbacks and setting changes with actor, timestamps, hashes and metadata. Failed turns are redacted and persisted as an assistant message so reload shows what happened. Deleting a conversation cascades/deletes messages, plans, artifacts, tool calls, vault secrets and snapshots.

> Note: the snapshot helper reads `/api/core/backup/backups` and reverts via `/api/core/backup/revert_backup/{backup}`. Verify those endpoints against your OPNsense version in a test VM before relying on rollback for management-interface changes.

## UI

- **Layout:** collapsible conversation sidebar with recency groups, new chat, Settings, Activity; center chat; right artifact drawer; mobile drawer and responsive composer.
- **Chat:** streaming-ready SSE events for turns, tool calls, plans, artifacts and notices (handles LF/CRLF/CR frames); optimistic user messages; auto-titled conversations; copy; optional read-aloud per message; collapsible reasoning; quick-action cards on empty states.
- **Plans:** risk/status badges, step timeline with expandable previews/args/results/errors, secure secret inputs, typed high-risk confirmation, countdown auto-revert banner, Approve/Reject/Keep/Rollback actions.
- **Tool cards:** read/proposal/meta labels, risk badge, expandable sanitized arguments and results; persisted tool history toggle.
- **Artifacts/widgets:** right-hand drawer + artifact strip for `mermaid`, `topology` (interactive SVG), `chart` (ECharts), `metrics` (status cards), `table`, `diff` and `markdown`; JSON dumps from oversized tool results are available via the strip. `artifact.create` visual artifacts auto-open when created. Copy/download JSON or SVG.
- **Attachments & extension cards:** composer upload/preview/remove chips; message thumbnails/file download; Settings cards for Soul & system instructions, Token savers, Storage & retention (stats + Prune now), Skills/playbooks, Memory providers, MCP servers, OPNsense connection/proxy, providers/catalog/Jev/OAuth, Server STT/TTS, voice preferences and About.
- **Markdown:** sanitized HTML (`DOMPurify`), tables, lists, code blocks, inline `mermaid` fences rendered lazily with strict security mode.
- **Input, voice & mobile:** multipart attachments via picker/drag/drop/paste plus message previews/downloads; browser Web Speech dictation/read-aloud with server STT/TTS preference and provider test playback; Live voice loop gated on configured STT+TTS; responsive mobile layout.
- **Settings:** OPNsense connection/proxy, Soul & system instructions, Token savers, Storage & retention, Skills & playbooks, Memory, MCP servers, provider CRUD/templates/catalog, Jev config + test, OAuth status, Server STT & TTS, router notes, browser voice preferences, about/safety.
- **Activity & audit:** filterable timeline with category filter and expandable metadata; requires configure scope.
- **Theming/accessibility:** dark/light themes, keyboard shortcuts (`Enter` send, `Shift+Enter` newline, `Esc` closes artifacts), focus rings, aria labels/live regions, reduced-motion support.

### Chat-tool parity notes

Surveyed common chat/agent UI expectations against [`docs/chat-product-review.md`](docs/chat-product-review.md):

- **Done:** multi-provider models + catalog, streaming-ready SSE protocol (provider transport still non-streaming), approvals/audit/snapshots/auto-revert, rich artifacts/widgets, markdown, image/file attachments + vision, MCP servers, skills/playbooks, memory (local + Mem0/Zep), router notes and SOUL.md, browser + server STT/TTS, Live voice mode, retention/storage pruning, token savers, proxy support, slash commands (`/caveman`, `/help`), responsive mobile UI.
- **Deferred/roadmap:** token-by-token provider streaming, per-conversation model picker, conversation export/regenerate/branching, vector RAG knowledge base, web search/URL reader tools, OAuth/IAM connectors, subagents, scheduled automations/monitors, browser realtime duplex voice, live derived topology/metrics tools.

## Install

### From `opnsense-packages` (recommended when released)

Once a `v*` release exists:

```sh
fetch -o /tmp/bootstrap.sh https://github.com/hongkongkiwi-selfhosted/opnsense-packages/releases/latest/download/bootstrap.sh && sh /tmp/bootstrap.sh
pkg install os-routerchat
```

Then open **Services → RouterChat**, go to **Settings → OPNsense connection**, and enter:

- an OPNsense API key/secret (create a dedicated local user under **System → Access → Users** and generate an API key; grant `RouterChat` and `RouterChat - configure` ACLs as appropriate),
- optional CA certificate path if the OPNsense WebGUI certificate is self-signed (the default URL uses the system hostname/domain from OPNsense),
- optional outbound HTTP proxy URL (loopback is always bypassed),
- optional URL override, token TTL and auto-revert delay.

Then add an LLM provider under **Settings → LLM providers** (or local Ollama), review **Settings → Soul & system instructions / Token savers / Storage & retention**, and configure optional Jev, MCP servers, skills, memory and Server STT/TTS. Live voice mode requires server STT and TTS enabled; without them dictation/read-aloud fall back to browser Web Speech where supported.

### From a source checkout (development)

```sh
sh scripts/build-ui.sh          # builds ui/build (Node + npm)
sh scripts/build-freebsd.sh     # native on FreeBSD; cross-compiles on macOS/Linux
sh scripts/build-pkg.sh         # stages + builds os-routerchat-<version>.pkg (works on macOS/Linux too)
sh scripts/deploy.sh root@<opnsense-ip>   # rsync-style tar deploy + reload
```

`build-pkg.sh` uses `scripts/make_pkg.py` to emit the same zstd/ustar pkgng archive layout as `pkg create` (including `+COMPACT_MANIFEST`, `+MANIFEST`, BLAKE2b base32 file checksums, and install/deinstall scripts) so release packages can be prepared off-box. `dist/os-routerchat-<version>.pkg` and its `.sha256` sidecar are produced. CI builds both FreeBSD 14 and 15 ABIs (`FreeBSD:14:amd64` / `FreeBSD:15:amd64`) and publishes ABI-qualified assets like `os-routerchat-<version>-FreeBSD15.pkg` for the signed `opnsense-packages` catalog.

On FreeBSD, `sudo pkg install os-routerchat-<version>.pkg` or `pkg add`. `scripts/install.sh` installs a source tarball that already contains a FreeBSD binary and `ui/build`; otherwise use the `.pkg`.

### Uninstall

`pkg delete os-routerchat` stops the service, removes plugin files/config and leaves `/var/db/routerchat` (conversations/plans/audit) unless removed manually; `scripts/uninstall.sh` removes data, files and the `routerchat` service user. The inert `OPNsense/RouterChat` node remains in `config.xml`, matching OPNsense plugin conventions.

## Development

```sh
# Everything offline: PHP lint, shell/XML/JSON, Rust tests, UI check+build, Python suites
./scripts/dev-check.sh

# Daemon only
(cd daemon && cargo test --locked)      # 97 unit/integration tests

# Local daemon + SPA (dev; no OPNsense/plugin or lighttpd needed)
(cd daemon && cargo build --locked)
mkdir -p .routerchat-dev
cat > .routerchat-dev/config.toml <<'EOF'
[server]
data_dir = ".routerchat-dev"
web_dir = "ui/build"
listen = "127.0.0.1:8610"
internal_listen = "127.0.0.1:8611"
EOF
./daemon/target/debug/routerchatd serve --config .routerchat-dev/config.toml
# In another shell (same data dir for token.key):
./daemon/target/debug/routerchatd mint-token --config .routerchat-dev/config.toml --user dev --scopes ask,configure
# Self-contained test (served by the daemon itself, API at /routerchat-api):
#   http://127.0.0.1:8610/routerchat/?token=<token>
# Or Vite dev server with proxy to 8610:
#   (cd ui && npm run dev)  ->  http://127.0.0.1:5173/routerchat/?token=<token>
```

Local config details:

- `NODE_ENV=production` in some shells makes `npm ci` skip devDependencies; `scripts/build-ui.sh` and the CI workflow force `NODE_ENV=development ... --include=dev`.
- UI checks: `cd ui && npm run check && npm run build`; static output is `ui/build` and uses base path `/routerchat`.
- Template tests need `jinja2` (CI installs it; local `.venv` is ignored by git).
- Package builder tests use Python 3.14+ `compression.zstd` if available, otherwise the `zstd` CLI; the FreeBSD CI job installs `python3 zstd` (and `pkg` validates the real install path).

### Repository layout

```
Makefile, pkg-descr, LICENSE, README.md
daemon/                    Rust daemon (library + routerchatd binary + migrations)
  src/agent/               turn loop, token_saver.rs, knowledge.rs, soul.rs
  src/attachments.rs       attachment validation/text extraction/vision context
  src/audio.rs             OpenAI-compatible server STT/TTS + token vault
  src/mcp.rs               Streamable-HTTP MCP client + server CRUD
  src/memory.rs            local SQLite + Mem0/Zep memory providers, auto-recall
  src/retention.rs         conversation/message/audit/attachment pruning + stats
  src/skills.rs            built-in and custom playbooks
  src/tools/               typed registry + validation/preview/execution
  src/plan/                hashing, validation, approvals, snapshot/rollback/auto-revert
ui/                        SvelteKit SPA (static adapter, base /routerchat)
  src/lib/components/      artifact widgets (Mermaid, Topology, Chart, Metrics, Table, Diff, Markdown), AttachmentList
src/opnsense/...           OPNsense plugin tree (MVC PHP, model/ACL/menu, Volt shell, configd, templates)
src/usr/local/etc/...      rc.d service, lighttpd proxy include, runtime README
scripts/                   build-freebsd, build-ui, build-pkg, make_pkg.py, deploy, install, uninstall, dev-check
tests/                     test_packaging.py, test_templates.py, test_routerchat_ctl.py, test_pkg_builder.py
docs/                      chat-product-review.md (competitive/gap review)
.github/workflows/ci.yml   Test & Release (PHP/plugin, Rust, UI, FreeBSD pkg, release + catalog notify)
```

### Implemented tool packs (v0.2.0)

- **Read — system/diagnostics:** `system.status`, `system.inventory`, `firmware.info`, `firmware.status`, `services.list`, `diagnostics.dns_reverse_lookup`, `diagnostics.arp_list`, `diagnostics.ndp_list`, `diagnostics.route_table`, `diagnostics.firewall_log`, `diagnostics.system_health_reports`, `diagnostics.system_health`.
- **Read — interfaces/firewall/NAT:** `interfaces.overview`, `interfaces.vlans.list`, `interfaces.assignment.list`, `firewall.rules.list`, `firewall.rule.get`, `firewall.aliases.list`, `firewall.port_forwards.list`, `firewall.source_nat.list`.
- **Read — DNS/DHCP/routing/VPN:** `dns.host_overrides.list`, `dhcp.kea_leases4.list`, `dhcp.kea_leases6.list`, `dhcp.isc_leases4.list`, `dhcp.kea_subnets4.list`, `dhcp.kea_reservations4.list`, `routing.static_routes.list`, `routing.gateway_status`, `wireguard.servers.list`, `wireguard.clients.list` (private keys/PSKs redacted before model context).
- **Write (plan-only → approval):** `firewall.rule.create`, `firewall.rule.toggle`, `firewall.rule.delete`, `firewall.filter.apply`, `firewall.alias.create`, `interfaces.vlan.create`, `dns.host_override.create`, `routing.static_route.create`, `firewall.port_forward.create`, `dhcp.kea_reservation4.create`, `mcp.call_tool`.
- **Read — extensions/memory:** `mcp.list_tools`, `skill.load`, `memory.search`.
- **Meta:** `plan.finalize`, `artifact.create`, `memory.save` (available in Ask and Configure; non-router memory only).

Endpoints and field names were checked against OPNsense core/plugin controllers and models, and Mem0/Zep/MCP shapes checked against current provider docs, but **all OPNsense write paths still need live firewall-VM tests** before production use. Missing write flows (interface assignment, DHCP subnet/pool creation, DNS general settings, WireGuard creation, firmware install/update, OpenVPN/IPsec, WiFi controllers, ping/traceroute jobs) are intentionally not faked; the prompt asks the model to flag a capability gap rather than invent an API.

### Retention, logs and router hygiene

- `retention` settings (Settings → Storage & retention; defaults on): max conversations 100, max messages/conversation 400, max audit rows 5000, audit 90 days, tool calls 30 days, attachments 30 days; stale unlinked uploads deleted after 24h.
- Pruning runs at startup, every 6 hours in the daemon, and on demand (`POST /api/v1/maintenance/prune`); conversations with pending/approved/executing/awaiting-confirmation plans are protected; messages/tool/attachment pruning skips protected conversations; orphaned vault/snapshot/transaction rows are removed; WAL is checkpointed after deletions.
- Storage stats (`GET /api/v1/maintenance/stats`) expose DB/WAL bytes and per-table counts; log files rotate once at 5 MiB (`server.log_max_bytes`); rc.d sends logs to syslog via `daemon(8) -S -T`. Tool results are capped at 8k chars by default with full redacted artifacts; secrets are purged after execution/failure.

### Roadmap

- **Streaming transport:** true token streaming from `genai` (`exec_chat_stream`) into the existing `message.delta` SSE events.
- **OPNsense packs:** interface assignment + DHCP subnet/pool/interface config, Kea DHCPv6/RADVD, Unbound general/forwarder settings, WireGuard server/client creation with generated keys, OpenVPN/IPsec, firmware/plugin install/update, ping/traceroute/capture job tools, plugin service packs (HAProxy/Caddy/Captive Portal).
- **WiFi controllers:** UniFi Network Application + TP-Link Omada adapters, coordinated guest-WiFi plans (VLAN/DHCP/firewall/WLAN) with secure PSK fields and topology integration.
- **Providers & chat UX:** wire subscription OAuth connectors (Copilot device flow first, then ChatGPT/Claude PKCE) and cloud IAM connectors; per-conversation model picker; conversation export/regenerate/branching.
- **Knowledge & web:** vector RAG knowledge base for runbooks (strict size limits), optional read-only web search/URL reader tools through the configured proxy.
- **Voice:** browser realtime duplex STT/TTS (WebRTC/realtime APIs), voice selection per conversation, server-side audio transcripts/audit metadata.
- **Extensibility & ops:** MCP resources/prompts support, filesystem-loaded skills directory, bounded subagents, scheduled monitor checks; crash-surviving configd/watchdog auto-revert; live OPNsense VM validation of backup/revert and write endpoints.
- **Rich output:** live derived topology tool (interfaces/VLANs/gateways/APs) and metric-series tool feeding the existing topology/chart/metrics renderers.

## Related OPNsense Plugins

Part of the [`hongkongkiwi-selfhosted`](https://github.com/hongkongkiwi-selfhosted) plugin collection:

- **[`opnsense-packages`](https://github.com/hongkongkiwi-selfhosted/opnsense-packages)** — Unified signed FreeBSD/OPNsense `pkg` repository.
- **[`os-authmonkey`](https://github.com/hongkongkiwi-selfhosted/opnsense-os-authmonkey)** — Self-hosted identity provider, forward-auth SSO and OAuth 2.1 server for MCP clients.
- **[`os-unifi-frontend`](https://github.com/hongkongkiwi-selfhosted/opnsense-os-unifi-frontend)** — Manage an existing UniFi Network Application from OPNsense with an embedded console and MCP server.
- **[`os-whatsapp-bridge`](https://github.com/hongkongkiwi-selfhosted/opnsense-os-whatsapp-bridge)** — Always-on pure-Rust WhatsApp bridge with REST + SSE API.

## Contributing

Run `./scripts/dev-check.sh` before opening a PR; update `CHANGELOG.md` for user-visible changes; never commit secrets, keys, `dist/`, `target/`, `ui/build/` or `node_modules/`. See [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md).

## License

BSD-2-Clause — see [LICENSE](LICENSE).
