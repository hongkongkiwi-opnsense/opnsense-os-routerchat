# Security Policy

## Reporting a Vulnerability

Please report security issues privately via GitHub Security Advisories at
https://github.com/hongkongkiwi-selfhosted/opnsense-os-routerchat/security/advisories.

## Security Model

- **No shell / no arbitrary API tool.** The model only invokes typed tools with
  fixed OPNsense endpoints. Risk tiers and approval are enforced in Rust.
- **Ask vs Configure.** Ask exposes read tools only. Configure write calls are
  captured as plan steps and only executed after explicit human approval. The
  approval binds a SHA-256 hash of ordered tool names and canonical arguments.
- **High-risk changes.** Typed firewall-hostname confirmation is required and
  auto-revert arms unless the operator confirms with **Keep changes**. Rollback
  uses a pre-change snapshot.
- **Scoped tokens.** The browser receives a short-lived HMAC token minted over a
  0600 Unix socket by a root configd helper. Scope is derived from OPNsense ACL
  privileges, not requested by the client. Tokens are refreshed on POST with
  CSRF via the PHP session API.
- **Non-root daemon.** `routerchatd` runs as the `routerchat` user. OPNsense API
  credentials live in `/etc/rc.conf.d/routerchat` (0600 root), are exported by
  rc.d into the daemon environment, and are not written into the daemon config
  file. The internal mint socket is 0600.
- **Secrets.** Provider keys, controller credentials and plan secrets are
  encrypted at rest (ChaCha20-Poly1305) under `/var/db/routerchat` (0700).
  Provider API keys are write-only from the UI/API. Tool results are redacted
  (`password`, `secret`, tokens, PSKs, private keys, Bearer headers) before
  model context or storage. Raw `config.xml` is never sent to a provider.
- **SSE / API exposure.** The daemon listens on `127.0.0.1:8610` and is only
  reached through the OPNsense lighttpd proxy on the existing HTTPS web GUI.
  All `/api/v1/*` endpoints require a valid scoped bearer token; only
  `/healthz` is unauthenticated. There is no CORS allowlist because the SPA is
  same-origin.
- **OAuth/IAM.** PKCE/device-flow foundations and encrypted account storage
  schema exist; subscription connectors are not wired yet. API-key and local
  providers are the supported path. Do not enable OAuth/IAM auth types until
  the connector layer is implemented.
- **Auto-revert durability.** The auto-revert timer currently runs inside the
  daemon process. If the daemon dies during a high-risk window the revert will
  not fire; a configd watchdog helper is planned. Validate rollback on a test
  VM before relying on it for management-interface changes.
- **Untrusted tool output.** Tool results are treated as untrusted data in the
  system prompt; Jev/heuristics may flag injection suspicion, but no model
  output can approve or execute changes.
- **Limits.** Message size, tool output size, setting/note size, secret length
  and plan step count are bounded; request bodies use axum size limits.

## Deployment Notes

- Create a dedicated OPNsense local user/API key with only the ACL privileges
  the assistant should have (`RouterChat` for read-only; `RouterChat - configure`
  for plans/settings). The API key is effectively privileged per its OPNsense
  ACLs; protect it like an admin credential.
- Leave the OPNsense URL as the system FQDN so the WebGUI certificate matches;
  or configure a CA certificate path. Plain HTTP requires `allow_http` and
  should be limited to labs.
- Use TLS for any remote/local OpenAI-compatible provider; provider base URLs
  are admin-configured (not model-controlled) to avoid SSRF.
- The provider base URL can point at a local model (Ollama/vLLM/LM Studio) if
  router data must stay on the firewall.
