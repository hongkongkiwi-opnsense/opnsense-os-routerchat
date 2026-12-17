<div align="center">

# os-routerchat

**A planned ChatOps assistant for OPNsense — manage and configure your router from a chat interface with explicit, auditable approvals.**

<p>
  <a href="https://github.com/hongkongkiwi-opnsense/opnsense-os-routerchat/actions/workflows/ci.yml"><img src="https://github.com/hongkongkiwi-opnsense/opnsense-os-routerchat/actions/workflows/ci.yml/badge.svg" alt="CI Status" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-BSD--2--Clause-blue.svg" alt="License: BSD-2-Clause" /></a>
  <img src="https://img.shields.io/badge/status-planning%20stub-orange.svg" alt="Planning stub: no package yet" />
  <img src="https://img.shields.io/badge/OPNsense-24%20%2F%2025%20%2F%2026-D94F00.svg" alt="OPNsense 24 / 25 / 26" />
  <img src="https://img.shields.io/badge/FreeBSD-14%20amd64-AB2B28.svg" alt="FreeBSD 14 amd64" />
</p>

</div>

---

## Status

This repository is a **planning stub**. There is no daemon, OPNsense plugin, release,
or installable package yet. The repository exists to collect the design and scope for a
router-management chatbot that integrates with OPNsense and the other
`hongkongkiwi-opnsense` services.

## Planned Scope

- **Chat-driven OPNsense operations**: answer status/troubleshooting questions and
  propose configuration changes over a chat interface.
- **Explicit approval workflow**: destructive or firewall-affecting operations require
  clear confirmation and produce audit trails; no silent config mutations.
- **Integration with the plugin collection**: reuse OPNsense configd actions, service
  APIs, and optional MCP/LLM credentials from sibling plugins rather than duplicating
  privileged logic.
- **Native OPNsense packaging**: a future `os-routerchat` plugin (`VPN`/`Services` area)
  with a Rust daemon, MVC UI, ACLs, syslog, and a FreeBSD `pkg` release in the unified
  [`opnsense-packages`](https://github.com/hongkongkiwi-opnsense/opnsense-packages)
  catalog.

## Installation

No package or source installer exists yet. Once implementation starts, installation
will follow the same options as the other public plugins:

- `opnsense-packages` signed `pkg` repository (after a `v*` `.pkg` release)
- GitHub Releases `.pkg` and prebuilt binary
- source/SSH deployment from a development checkout

Until then, use the other plugins in the collection for operational management.

## Development

There is no project code or test suite yet. Proposed implementation work will add the
plugin metadata (`Makefile`, `pkg-descr`, `src/opnsense/version/routerchat`), a Rust
daemon, PHP/MVC surfaces, and the standard test + FreeBSD package workflow.

The lightweight CI currently checks that this stub README/LICENSE stay valid and keep
canonical organization links.

## Related OPNsense Plugins

Part of the [`hongkongkiwi-opnsense`](https://github.com/hongkongkiwi-opnsense) OPNsense plugin collection:

- **[`opnsense-packages`](https://github.com/hongkongkiwi-opnsense/opnsense-packages)** — Unified signed FreeBSD/OPNsense `pkg` repository.
- **[`os-authmonkey`](https://github.com/hongkongkiwi-opnsense/opnsense-os-authmonkey)** — Self-hosted identity provider, forward-auth SSO and OAuth 2.1 server for MCP clients.
- **[`os-unifi-frontend`](https://github.com/hongkongkiwi-opnsense/opnsense-os-unifi-frontend)** — Manage an existing UniFi Network Application from OPNsense with an embedded console and MCP server.

## License

BSD-2-Clause — see [LICENSE](LICENSE).
