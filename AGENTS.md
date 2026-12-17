# AGENTS.md — OPNsense RouterChat (`os-routerchat`)

## What this is

On-router ChatOps assistant for OPNsense. Package `os-routerchat`, menu
**Services → RouterChat** (`/ui/routerchat/`), PHP namespace
`OPNsense\RouterChat`, model mount `//OPNsense/RouterChat`. Rust daemon
(`routerchatd`) serves an API + static Svelte SPA over loopback TCP 8610
proxied by lighttpd; PHP mints scoped tokens over a private Unix socket.

## Architecture

- **Rust daemon (`daemon/`):** single crate, lib + `routerchatd` binary.
  - `agent/`: turn loop; read tools execute, write tools are captured as plan
    steps (never executed); `plan.finalize` ends a configure turn; `artifact.create`
    stores presentation artifacts and emits `artifact_created`; SSE events
    published through `events::EventHub` (replay buffer, seq ids).
    `knowledge.rs` holds the OPNsense brief/playbooks injected into prompts;
    `token_saver.rs` implements caveman reply modes, RTK-style JSON compaction,
    bounded tool output and history trimming (stored under settings key
    `token_savers`, defaults on). `/caveman` and `/help` handled without a model
    call; unknown slash text goes to the model.
  - `providers/`: `genai` 0.7 transport behind `LlmBackend`; provider keys
    encrypted in SQLite via `SecretBox`; `jev.rs` System One (`/v1/systemone`)
    client is optional/advisory only (resolved fresh each turn from provider
    settings); `catalog.rs` caches `models.dev/api.json`; `oauth.rs` holds
    PKCE/token/connector foundations (not wired to providers). Outbound HTTP
    clients go through `build_external_http_client(proxy, no_proxy, timeout)`
    using `NetworkConfig`; provider `config.proxy` overrides the global proxy.
  - `mcp.rs`, `skills.rs`, `memory.rs`, `attachments.rs`, `audio.rs`: Streamable
    HTTP MCP client + server CRUD (encrypted bearer token; `mcp.list_tools` read
    + plan-gated `mcp.call_tool` executed by PlanEngine), built-in/custom skills
    with prompt index + `skill.load`, local-default memory with optional Mem0/Zep
    adapters + auto-recall + `memory.search`/`memory.save`, image/text/file
    attachment storage/extraction/vision context (redacted HTML/plain-text
    extraction; raster images as genai Binaries), and OpenAI-compatible server
    STT/TTS with encrypted tokens.
  - `retention.rs`: retention settings + periodic/on-demand pruning of
    conversations/messages/tool calls/audit/attachments (active plans protected;
    orphan vault/snapshot rows; WAL checkpoint); storage stats; log rotation at
    `server.log_max_bytes` in `main.rs`.
  - `soul.rs` / root `SOUL.md`: compiled persona + router self-preservation rules,
    overridable via `soul_md` setting; `security::policy::assess_write_risk`
    auto-escalates connectivity-sensitive writes to HighRisk.
  - `opnsense/`: thin reqwest 0.13 + rustls/ring client. **No**
    `opnsense-client`/OpenSSL/aws-lc. Typed tool registry chooses endpoints;
    model never supplies URLs/paths. The OPNsense client is direct (never
    proxied).
  - `plan/`: validation, canonical JSON + SHA-256 approval hash, secret
    placeholders (`{"$secret":{"key","label"}}`), create → approve → snapshot →
    execute → status → rollback; high-risk plans require typed hostname
    confirmation and arm a 120s auto-revert task (`awaiting_confirmation` until
    `keep`; secrets purged after execution).
  - `http/`: axum 0.8. API mounted at `/api/v1` and `/routerchat-api/api/v1`
    (the latter is what lighttpd proxies). Auth is HMAC bearer token with
    `ask`/`configure` scopes; internal `/mint` only exists on the private Unix
    socket. Static SPA via tower-http `ServeDir` at `/routerchat`.
  - `store/`: SQLite via sqlx 0.8 (`sqlx::migrate!("./migrations")`), WAL,
    ChaCha20-Poly1305 secrets, master/token keys in `data_dir` mode 0600.
  - `security/`: token signer, risk tiers, redaction (`redact_text`/`redact_json`).
  - Config (`config.rs`): TOML has no secrets in production; OPNsense renders
    `/etc/rc.conf.d/routerchat` (0600 root) and rc.d exports
    `ROUTERCHAT_OPNSENSE_*` and optional `ROUTERCHAT_PROXY` to the daemon
    started with `daemon(8) -u routerchat`. `[network]` config supports
    `proxy`/`no_proxy`; loopback always bypassed.
- **UI (`ui/`):** SvelteKit 2 + Svelte 5 runes + Vite static build, base path
  `/routerchat`. `state.svelte.ts` holds bootstrap token/scopes/voice/theme;
  `api.ts` has bearer API + attachment upload/blob helpers + `opnsenseApi()`
  (`X-CSRF-Token` for PHP model API); `events.ts` SSE reconnect normalizes
  CRLF/CR; `audio.ts` browser dictation/TTS + `serverStt`/`serverTts` +
  MediaRecorder/energy-VAD `recordUtterance`. Components include Sidebar,
  TopBar, MessageList, Markdown (DOMPurify; no inline styles; links get
  noopener/noreferrer), PlanCard, ToolCallCard, ArtifactPanel (Mermaid/
  Topology/ECharts/metrics/table/diff/markdown/JSON; auto-open + strip),
  AttachmentList, Composer (upload/picker/drop/paste, server-STT dictation,
  browser fallback), Settings (Soul, Token savers, Storage & retention,
  Skills, Memory, MCP servers, providers/catalog/Jev/OAuth, Server STT/TTS,
  proxy, notes, voice), Activity. Chat page has tokenReady boolean (token
  refresh must not tear streams), Live voice loop, server-TTS read-aloud
  preference. CSS has responsive breakpoints 860/640 for mobile: dvh, safe
  areas, full-width artifact drawer, stacked forms, wrapped cards/toolbars,
  touch-sized controls and 16px mobile inputs.
- **PHP plugin (`src/opnsense/mvc/.../RouterChat/`):**
  - `IndexController`: ACL check; mints initial token via `Client` (configd);
    `index.volt` renders a bootstrap `<div data-bootstrap data-csrf>` + fixed
    full-screen iframe to `/routerchat/` and refreshes tokens through
    `Api/SessionController` (POST, CSRF-protected by ApiControllerBase).
  - `Api/SettingsController`: `ApiMutableModelControllerBase` for the
    `//OPNsense/RouterChat` model; on save reloads template and calls
    `routerchat reload_service`. ACL `page-services-routerchat-configure` owns
    `api/routerchat/settings/*`; the normal ACL owns `ui/routerchat/*` and
    `api/routerchat/session/*`.
  - `Client.php`: configd bridge; validates username (no leading dash) and
    scopes; calls `routerchat mint_token|ctl_status|reload_service`.
  - `routerchat-ctl.py`: speaks raw HTTP over `/var/run/routerchat/routerchat-internal.sock`
    (0600, configd runs as root), prints flat JSON envelopes, exits 0 on handled
    errors (configd discards stdout on nonzero); `apply` reads
    `OPNsense/RouterChat/general/enabled` from `/conf/config.xml` and runs
    `rc.d/routerchat onerestart|onestop`.
- **Lighttpd (`src/usr/local/etc/lighttpd_webgui/conf.d/90-routerchat.conf`):**
  included automatically by OPNsense; proxies `/routerchat-api/` and
  `/routerchat/` to `127.0.0.1:8610` and sets `server.stream-response-body = 2`
  so SSE is not buffered.
- **Service (`src/usr/local/etc/rc.d/routerchat`):** `daemon(8) -r -R 10 -S -T
  routerchat -p /var/run/routerchat/routerchat.pid -u routerchat ... serve
  --config ...`; creates/chowns `/var/run/routerchat` and `/var/db/routerchat`
  (visible via `pluginctl`? no plugins.inc.d yet — service lifecycle uses
  rc.d/configd + Settings save; add `plugins.inc.d/routerchat.inc` when adding
  Services page integration).
- **Packaging (`scripts/build-pkg.sh` + `scripts/make_pkg.py`):** stages plugin
  tree + daemon binary + `ui/build` into `/usr/local/share/routerchat/web`;
  `make_pkg.py` emits a pkgng archive (`+COMPACT_MANIFEST`, `+MANIFEST`, zstd
  ustar, BLAKE2b legacy-base32 `2$...` file checksums, install scripts) so
  packages build on macOS/Linux as well as FreeBSD. Manifest post-install
  provisions `routerchat` user/group, dirs, configd restart, migrations,
  template reload, `routerchat reload_service`, lighttpd restart and
  `rc.configure_plugins POST_INSTALL`. Default ABI `FreeBSD:14:amd64` off-box;
  `.sha256` sidecar is written next to the `.pkg`.

## Commands

```sh
./scripts/dev-check.sh          # PHP lint, shell/XML/JSON, cargo test, UI check+build, Python suites
sh scripts/build-ui.sh          # Svelte static SPA into ui/build
sh scripts/build-freebsd.sh     # native on FreeBSD; cross-compiles with sysroot on macOS/Linux
sh scripts/build-pkg.sh         # stage + scripts/make_pkg.py -> dist/os-routerchat-<ver>.pkg (+ .sha256)
sh scripts/deploy.sh root@<ip>  # sync plugin + binary + SPA, reload on box
python3 tests/test_packaging.py
python3 tests/test_templates.py # needs jinja2
python3 tests/test_routerchat_ctl.py
python3 tests/test_pkg_builder.py
(cd daemon && cargo test --locked)
(cd ui && npm run check && npm run build)  # NODE_ENV=development if devDeps missing
```

## Non-obvious invariants

- **Never execute write tools during planning.** `ToolKind::Write` capture returns
  `{"status":"proposed"}`, `AgentService::handle_tool_call` appends a `DraftStep`.
  Only `PlanEngine::approve_and_execute` runs `execute_write`.
- **Approval hash** covers ordered `tool_name|canonical_json(args)`; previews/titles
  are display-only. `Store::approve_plan` checks `status='pending_approval'` and
  hash equality atomically. Do not change step args after approval.
- **High-risk = `RiskTier::HighRisk`** (currently set by tests/registry edits;
  registry write tools default `PlanWrite`). High risk requires typed hostname
  confirmation and transitions to `awaiting_confirmation` + `auto_revert_at`;
  `keep_plan` takes the plan write lock and makes the plan `completed`; the
  auto-revert timer also takes the write lock before re-reading status so it
  cannot roll back a kept plan. If snapshot fails, no write runs and per-plan
  secrets are purged. Auto-revert currently lives in the daemon task
  (crash-surviving configd watchdog is roadmap).
- **Conversation deletion** deletes artifacts, tool_calls, vault secrets,
  snapshots and change transactions for the conversation's plans in one
  transaction before deleting the conversation (messages/plans cascade).
- **Attachments** live in `attachments` (conversation FK cascade) with
  `message_id` link; only validated/unlinked attachments can be sent; text is
  redacted/delimited and capped (24k/turn), images limited to 6 raster types;
  file endpoint serves only raster images/plain text inline with `nosniff`;
  unlinked uploads expire after 24h.
- **MCP calls are plan-only** from `PlanEngine::approve_and_execute` via
  `McpApi`; runtime token is encrypted; results redacted. No arbitrary server
  launch/stdio spawn — HTTP/HTTPS Streamable HTTP only.
- **Memory/skills** use settings keys `memory` / `custom_skills`; provider
  tokens encrypted in `secret_vault` (`memory:{provider}`); remote memory errors
  fall back to local SQLite; built-in skills cannot be deleted/overridden by
  custom names. `memory.save`/`artifact.create` are Meta tools (not router
  writes), available in ask.
- **Audio** config in settings key `audio`; tokens in `audio:stt`/`audio:tts`;
  server STT/TTS endpoints proxy OpenAI-compatible providers via external HTTP
  client; disabled providers fail before any network call. Live mode is browser
  side and requires both STT+TTS enabled.
- **Retention** settings key `retention`; pruning never removes conversations
  with pending/approved/executing/awaiting_confirmation plans; deletion helper
  SQL must stay in sync with `Store::delete_conversation`.
- **Secret placeholders** are validated in `tools/executor.rs` (`text_arg_ok`
  accepts `{"$secret":...}`); `plan::hash::collect_secret_requirements` lists
  them for the UI; `set_plan_secrets` encrypts in `secret_vault` keyed
  `{plan_id}:{key}`; `substitute_secrets` runs immediately before execution;
  secrets are deleted after execution. Never log/audit values.
- **Tool results are redacted** (`redact_json_owned`) before model context and
  storage; big results (> `limits.max_tool_output_chars`, or the token-saver
  `tool_output_chars` budget of 8000 when compact tools is on) become JSON
  artifacts with a preview. `security/redact.rs` masks sensitive JSON keys
  (`password`, `privkey`, `psk`, tokens, ...) and text patterns (quoted values,
  PEM blocks, Basic/Bearer). Errors persisted/audited/SSE'd are redacted too.
- **Artifact tool** (`artifact.create`, Meta, available in ask) accepts only
  `mermaid|topology|chart|metrics|table|diff|markdown`, validates shape/limits
  (<=64 KiB spec) and stores presentation data only; never treat as a write.
- **Token savers default on:** `token_savers` settings (`caveman: lite`,
  compact tool results, RTK-style drop-null JSON compaction, bounded history
  120k chars / 24 messages, 8000-char tool output) are loaded each turn from
  settings; UI saves via `PUT /api/v1/settings/token_savers` with `{value}`.
  `build_history` always keeps the newest message. `/caveman` updates settings
  without calling the model.
- **Proxy:** `NetworkConfig.proxy` (env `ROUTERCHAT_PROXY` or `HTTPS_PROXY`
  fallback) applies only to external provider/catalog/Jev HTTP clients via
  `build_external_http_client`; loopback is always in `NoProxy`. Per-provider
  `config.proxy` overrides global. The OPNsense client stays direct. Proxy URL
  is rendered into 0600 `rc.conf.d`, not `config.toml`.
- **Ask mode rejects write calls** even if the model invents one; only
  `tools.for_mode(mode)` schemas are advertised.
- **API paths double-mounted:** lighttpd forwards `/routerchat-api/...` unchanged,
  so handlers are nested at both `/api/v1` and `/routerchat-api/api/v1`. Keep both.
- **PHP CSRF header:** Send `X-CSRF-Token` (PHP maps to `HTTP_X_CSRFTOKEN` which
  ApiControllerBase checks via `getHeader('X_CSRFTOKEN')`). `opnsenseApi()`
  does this with `app.csrfToken` from the PHP bootstrap JSON.
- **Bootstrap JSON in Volt:** passed in `data-bootstrap='{{ bootstrap_json }}'`
  (HTML-escaped attribute; DOM decodes entities; `JSON_HEX_*` keeps it inert).
  Parent sets `window.ROUTERCHAT_BOOTSTRAP` and posts `routerchat:token` on
  refresh; the SPA reads `window.parent.ROUTERCHAT_BOOTSTRAP`.
- **Config schema:** `+TARGETS` renders secret-free `/usr/local/etc/routerchat/config.toml`
  and 0600 `/etc/rc.conf.d/routerchat`; rc.d exports `ROUTERCHAT_OPNSENSE_URL`,
  `..._API_KEY`, `..._API_SECRET`, optional `..._CA_CERT`, `..._ALLOW_HTTP`,
  and optional `ROUTERCHAT_PROXY` from `outbound_proxy`.
  `Config::apply_env_overrides` applies them. Do not put keys or proxy URLs in
  `config.toml`.
- **Model fields:** `RouterChat.xml` includes `outbound_proxy` (http/https URL
  or empty); Settings UI saves it via `/api/routerchat/settings/set`.
- **Production public endpoint is loopback TCP 127.0.0.1:8610**, not the Unix
  socket (still supported for dev/tests via `[server] listen`). Internal mint
  socket is 0600 and reached only by root configd helper. Keep it that way.
- **`NODE_ENV=production`** can skip devDeps in npm; scripts/CI force
  `NODE_ENV=development` + `--include=dev`.
- **Version bump:** Makefile `PLUGIN_VERSION`, `daemon/Cargo.toml`,
  `src/opnsense/version/routerchat` must move together; `tests/test_packaging.py`
  enforces it.
- **`ui/build/` is gitignored** but required by `build-pkg.sh`/`deploy.sh`;
  build it first. SPA base path must stay `/routerchat` (Rust serves assets at
  `/routerchat`, PHP iframe loads `/routerchat/`).
- **genai transport is non-streaming today:** provider calls use `exec_chat` and
  emit final content on `message_completed`; the UI/SSE protocol already accepts
  `message.delta`/`reasoning_delta` for when `exec_chat_stream` is wired.
- **`test_templates.py`** needs `jinja2` (CI installs; local uses `.venv`).
  `dev-check.sh` uses `python3`; install jinja2 or run via `.venv/bin/python`.
- **Bundled SQLite** (`libsqlite3-sys`) and ring compile C; FreeBSD VM CI has a
  native toolchain. No OpenSSL/aws-lc/cmake dependencies.
- **Untested live:** OPNsense backup/revert endpoint shapes, local self-signed
  HTTPS and v0.2.0 read/write packs (Unbound override, static route, port
  forward, Kea reservation, diagnostics) are implemented against core/plugin
  source and mock tests, not yet verified on a live firewall VM. Similarly MCP,
  Mem0/Zep memory adapters and server STT/TTS are tested at parser/config/mock
  level but not against live third-party endpoints in CI. Validate in a VM /
  staging provider before relying on rollback or writes; there is no
  shell/arbitrary API tool.
- **Harness choice:** own typed Rust tool/plan harness (no fx embedding); fx's
  shell/file tools would bypass approval/snapshot safety. See README "Tool
  harness" for borrowed context-compaction/skills ideas.
