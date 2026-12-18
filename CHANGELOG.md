# Changelog

## 0.2.3 - 2026-12-18

### Fixes
- **rc.d supervisor tracking and stop cleanup:** pass a dedicated supervisor
  pidfile (`-P`) to `daemon(8)`, stop the supervisor/children and remove
  pidfiles/sockets on stop, so restart leaves one daemon instance and the
  root-only internal socket stays intact.

## 0.2.2 - 2026-12-18

### Fixes
- **rc.d command wiring:** wire `start_cmd`, `stop_cmd` and `stop_postcmd`
  to the RouterChat rc.d functions so rc.subr can start/stop/restart the
  daemon; add packaging regression checks for the wiring.

## 0.2.1 - 2026-12-18

### Fixes
- **RouterChat service template fixed:** `routerchat_rc.conf.d` now reads
  OPNsense's top-level `system.hostname` / `system.domain` values instead of
  the absent `OPNsense.system` path. Template reload now renders
  `/etc/rc.conf.d/routerchat` and the daemon starts after package install.
- **FreeBSD 14/15 packages and catalogs:** CI builds both ABI packages and the
  official `opnsense-packages` source publishes per-ABI signed catalogs
  (`pkg-catalog` for FreeBSD 14 and `pkg-catalog-15` for FreeBSD 15).

## 0.2.0 - 2026-12-17

Review, hardening and feature pass: broader OPNsense packs, OPNsense knowledge
and installed-plugin inventory, rich widgets/artifacts, default-on token savers,
outbound proxy support, and cross-platform `.pkg` preparation.

### Safety / correctness review fixes
- **Auto-revert race fixed:** `keep_plan` now takes the plan write lock; the
  auto-revert timer re-checks status while holding the same lock, so a kept plan
  cannot be rolled back.
- **Snapshot failure cleanup:** if the pre-execution snapshot fails, no write
  runs, per-plan vault secrets are purged, plan status becomes `failed`, and the
  redacted error is audited/returned.
- **Error redaction:** plan step failures, snapshot failures, turn errors and
  persisted error messages are redacted before logs/audit/SSE/storage.
- **Stronger scanning:** redaction now masks WireGuard `privkey`/`psk`, quoted
  values with spaces, and Basic/Bearer credentials; secret placeholders are
  validated in `create_plan`; write-tool risk floor cannot be lowered by a step;
  UUID validation rejects path-like segments.
- **Conversation deletion** cleans artifacts, tool calls, vault secrets,
  snapshots and change transactions in one transaction; SSE parser accepts
  CRLF/CR frames; token refresh no longer tears down an active stream; failed
  turns persist a redacted assistant message.
- **Jev** provider settings are resolved fresh each turn (no restart needed).

### OPNsense knowledge, inventory and tools
- **System prompt** now injects a source-verified OPNsense operational brief and
  playbooks (`agent/knowledge.rs`), plus tool/artifact guidance; token-saver
  style and trimmed-history notes are included.
- **`system.inventory`** summarizes `core/firmware/info` (product/version,
  installed/configured `os-*` plugins, package counts, changelogs) and system
  status instead of dumping package lists.
- **New read tools:** diagnostics (reverse DNS, ARP, NDP, route table, firewall
  log, RRD system health), Unbound host overrides, Kea DHCPv4/v6 leases/subnets/
  reservations, legacy ISC leases, static routes, gateway status, WireGuard
  servers/clients, NAT port forwards/outbound NAT, interface assignments.
- **New plan-gated writes:** Unbound host override (A/AAAA/MX/TXT) + reconfigure;
  static route + reconfigure; destination-NAT port forward + firewall apply;
  Kea DHCPv4 reservation + reconfigure.
- Write previews, validation and titles added for every new write tool.

### Token savers (default on)
- New `token_savers` settings (UI + backend): caveman style `off|lite|full|ultra`
  (default `lite`), compact tool results (8000-char budget, full result kept as
  artifact), RTK-style null-elision JSON compaction, bounded history (120k chars
  / 24 messages), plus `/caveman` and `/help` slash commands handled without a
  model call.

### Rich UI / artifacts
- New `artifact.create` tool (available in Ask mode, presentation-only, schema/
  size validated) for mermaid, topology, chart, metrics, table, diff and
  markdown artifacts; visual artifacts auto-open and appear in an artifact strip.
- New `MetricsBlock`, `TableBlock`, `DiffBlock` Svelte components (status cards,
  scrollable tables, colorized unified diffs) wired into `ArtifactPanel`.
- Settings adds Token savers controls and outbound proxy field; composer shows
  `/caveman` hint; quick cards request artifacts/inventory where relevant.

### Proxy and networking
- Global outbound HTTP(S) proxy for provider, catalog and Jev requests via
  `[network]` config / `ROUTERCHAT_PROXY` / `HTTPS_PROXY`, with loopback always
  in `no_proxy`; per-provider `config.proxy` override; OPNsense API stays direct.
- OPNsense model/template/rc.d now carry `outbound_proxy` through 0600
  `rc.conf.d` (`ROUTERCHAT_PROXY`), never into `config.toml`; Settings UI saves
  it via the model API.

### Chat input, extensions, voice & router safety (same 0.2.0 pass)
- **Image/file attachments:** `0002_attachments.sql`, base64 upload + authenticated
  blob endpoint, text extraction/redaction/caps, raster-image vision parts in
  genai, generic binary metadata, composer picker/drop/paste/preview, message
  thumbnails/downloads, retention cleanup.
- **MCP servers:** `mcp.rs` Streamable-HTTP JSON-RPC client (JSON/SSE), encrypted
  bearer tokens, server CRUD/test API + Settings card, `mcp.list_tools` read and
  plan-gated `mcp.call_tool` executed only by PlanEngine.
- **Skills/playbooks:** built-in playbooks + custom skills, prompt index,
  `skill.load`, CRUD API + Settings UI.
- **Memory:** `0003_memories.sql` local default with tokenized search; Mem0 v3
  and Zep v4 adapters (encrypted tokens, local fallback), auto-recall prompt
  injection, `memory.search`/`memory.save`, Settings UI, local list/delete.
- **Server STT/TTS + Live mode:** OpenAI-compatible audio service/endpoints with
  encrypted tokens, presets, validation and test playback; dictation/read-aloud
  prefer server providers; separate Live voice loop (VAD → STT → chat → TTS)
  gated on configured STT+TTS; responsive/mobile CSS pass.
- **SOUL.md + router self-preservation:** compiled soul/override setting,
  automatic high-risk escalation for connectivity-sensitive writes, stronger
  prompt guardrails, retention/log rotation (5 MiB) and storage stats/prune UI.
- `docs/chat-product-review.md` competitive survey vs Open WebUI, LibreChat,
  LobeChat, Jan, AnythingLLM, OpenCode and fx.

### Packaging / CI / docs
- New `scripts/make_pkg.py`: cross-platform pkgng builder (zstd ustar, compact +
  full manifests, `2$` BLAKE2b base32 checksums, install/deinstall scripts,
  `.sha256` sidecar). `build-pkg.sh` uses it so `.pkg` artifacts build on macOS
  and Linux as well as FreeBSD; `tests/test_pkg_builder.py` validates the format.
- CI installs `python3 zstd` on FreeBSD, uploads `.sha256` sidecars, and runs the
  new builder test; packaging/template tests cover proxy fields and builder.
- CI builds FreeBSD 14.2 (`FreeBSD:14:amd64`) and FreeBSD 15.1
  (`FreeBSD:15:amd64`) packages and publishes both in the `v*` release with
  ABI-qualified filenames so the signed catalog can serve OPNsense 25.x and
  26.7+ clients from the same plugin release.
- README/AGENTS/llms updated with harness rationale (own Rust harness vs `fx`),
  OPNsense knowledge, tool pads, token savers, proxy, UI widgets and roadmap.
- Version bumped to `0.2.0` (Makefile, Cargo, version JSON).

## 0.1.0 - 2026-12-17

Initial implementation foundation: Rust daemon, Svelte chat UI, OPNsense plugin,
safe change-plan engine, provider layer and tooling.

### Daemon (`daemon/`, crate `routerchat-daemon`, binary `routerchatd`)
- **Agent loop** over `genai` 0.7 provider transport (`LlmBackend`); read tools run
  in Ask mode; write tools are captured as plan steps, never executed; `plan.finalize`
  completes a Configure turn; auto-finalizes when the model omits it; audit + SSE
  events (turn, reasoning, message, tool, plan, step, artifact, notice, error).
- **Safe plan engine:** canonical JSON + SHA-256 approval hash; validation
  (duplicate aliases/VLAN tags, apply ordering, tool arg constraints); snapshot
  before execution; sequential steps; failure stops the plan and leaves rollback;
  high-risk plans require typed firewall-hostname confirmation and arm an
  auto-revert timer (`awaiting_confirmation` → keep/rollback); secrets stored
  encrypted in a plan vault via placeholder substitution and purged after use.
- **Encrypted store:** SQLite (sqlx migrations, WAL) for conversations, messages,
  tool calls, plans/steps/approvals, artifacts, providers, OAuth foundations,
  WiFi controller table, settings, router notes, snapshots, transactions, audit;
  master/token keys generated 0600; ChaCha20-Poly1305 secrets.
- **OPNsense API client:** thin reqwest 0.13 + rustls/ring client (no OpenSSL,
  no aws-lc, no cmake); loopback HTTPS with optional CA certificate, redirect
  disabled, Basic API-key auth, JSON helpers, snapshot/revert helpers. Tool
  registry endpoints; no arbitrary path/URL from the model.
- **Tools (v0.1.0):** read `system.status`, `firmware.info`, `firmware.status`,
  `services.list`, `interfaces.overview`, `firewall.rules.list`, `firewall.rule.get`,
  `firewall.aliases.list`, `interfaces.vlans.list`; plan-only writes
  `firewall.rule.create/toggle/delete`, `firewall.filter.apply`,
  `firewall.alias.create`, `interfaces.vlan.create`.
- **Providers & catalog:** encrypted provider CRUD (`genai` adapters + local
  no-auth), models.dev catalog cache/search/refresh, templates, Jev
  `/v1/systemone` client + test endpoint + advisory pre-route hint, OAuth/PKCE
  foundations and connector status registry.
- **HTTP/SSE API:** axum 0.8, HMAC-SHA256 scoped tokens (`ask`/`configure`);
  internal `/mint` on 0600 Unix socket; public API mounted at `/api/v1` and
  `/routerchat-api/api/v1`; SSE replay/Last-Event-ID/heartbeats; static SPA
  serving; settings, notes, providers, catalog, Jev test, plan actions, audit,
  artifacts.
- **Security:** redaction of secrets/PSKs/PEM/Bearer before model context and
  storage; scoped token checks; config via env overlay for root-only rc.conf.d;
  non-root daemon via `daemon -u routerchat`.

### UI (`ui/`, SvelteKit 2 + Svelte 5 + Vite static)
- Chat workspace: conversation sidebar with recency groups, mode toggle
  Ask/Configure, live SSE state, optimistic sends, auto-title, quick-action cards,
  model/scope display, tool history toggle, artifact chip.
- Plan cards: risk/status badges, expandable step preview/args/results/errors,
  encrypted-secret inputs, high-risk typed confirmation, auto-revert countdown
  banner + Keep changes, Approve/Reject/Rollback.
- Rich output: sanitized markdown (marked + DOMPurify), inline/lazy Mermaid
  (`securityLevel: strict`), topology SVG renderer, ECharts chart renderer,
  artifact drawer with copy/download, tool-call cards.
- Settings: OPNsense connection via CSRF-protected plugin model API, provider
  templates/add/remove/enable with write-only keys, catalog search/refresh, Jev
  config + test, OAuth connector status, router notes, voice preferences, about.
- Activity & audit timeline with filters and expandable metadata.
- Optional browser voice: Web Speech dictation in composer, `speechSynthesis`
  read-aloud toggle + per-message speak.
- Dark/light themes, responsive layout, keyboard shortcuts, reduced-motion and
  aria labeling.

### OPNsense plugin (`src/`)
- `os-routerchat` plugin: model `//OPNsense/RouterChat`, ACLs
  `page-services-routerchat` / `page-services-routerchat-configure`, menu entry,
  MVC controllers (`IndexController`, `Api/SessionController`,
  `Api/SettingsController`), configd bridge `Client.php`, full-screen iframe
  shell with bootstrap/CSRF token and token refresh, use of `page-services-routerchat-configure`
  for configure scope.
- configd helper `routerchat-ctl.py` over private Unix socket (mint/status/apply),
  actions `mint_token`, `ctl_status`, `reload_service`.
- Jinja templates: secret-free `/usr/local/etc/routerchat/config.toml` (loopback
  TCP 8610; internal socket; TTL/auto-revert) and 0600 `/etc/rc.conf.d/routerchat`
  with OPNsense API secrets exported by rc.d; no secrets in daemon config.
- rc.d `routerchat`: `daemon(8) -r -R 10 -S -T routerchat -p ... -u routerchat`
  with env exports; lighttpd include proxying `/routerchat-api/` and
  `/routerchat/` to loopback 8610 with streaming enabled.
- Packaging/deploy tooling: build-freebsd (native + sysroot cross-compile),
  build-ui, build-pkg (stages plugin, binary, SPA; manifest provisions
  `routerchat` user/group, dirs, configd/migrations/template reload/lighttpd),
  deploy, install, uninstall, dev-check. CI: plugin/Rust/UI tests, FreeBSD
  14.2 package build, release + opnsense-packages catalog notification.

### Known limitations / next up
- Provider responses are non-streaming (`exec_chat`); UI/SSE transport is ready
  for token deltas.
- OAuth/IAM provider connectors, external WiFi controller adapters, broader
  OPNsense packs (DHCP/DNS/routing/VPN/diagnostics/firmware writes), playbooks,
  live topology/metrics tools, server-side STT/TTS and crash-surviving watchdog
  auto-revert are roadmap items.
- OPNsense backup/revert endpoint shapes have not been verified on a live VM.
- `opnsense-packages` catalog and org profile README updated for this release.
