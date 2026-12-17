/// Static OPNsense operational knowledge injected into the system prompt.
/// Kept compact on purpose: the model also receives the typed tool schemas and
/// real state via tools; this is the stable domain model/terminology.
pub const OPNSENSE_KNOWLEDGE: &str = r#"
OPNsense operational model (concise):
- OPNsense is a FreeBSD firewall/router with a PHP/Phalcon MVC UI, a Python configd service (sockets/actions), and config.xml as the source of truth. API endpoints are /api/<module>/<controller>/<action> with HTTP Basic auth using an OPNsense API key+secret (XML/JSON responses; HTTP 200 does not always mean success — inspect result/status fields).
- Interfaces: logical identifiers (wan, lan, opt1, ...) map to device names (igc0, em0, vtnet0, ix0, bridge0, ...). VLANs are 802.1Q devices created on a parent interface device with a tag (1-4094), then assigned to a logical interface. Firewall rules, DHCP, and DNS bind to interfaces/aliases, so verify the identifier and subnet before proposing changes.
- Firewall: filter rules (interface, action pass/block/reject, ip protocol inet/inet6, protocol, source/destination net+port, description) are ordered; aliases group hosts/networks/ports/URLs/MACs; NAT port forwards are destination NAT rules (interface, source, destination/port, target/local-port); outbound NAT is source NAT. Filter rules and NAT are staged in config and activated with a filter reload/apply. Always check existing rules and aliases first; avoid duplicate/conflicting broad rules.
- DHCP: modern OPNsense uses Kea DHCPv4/DHCPv6 (subnets/pools/reservations/options under kea API); legacy ISC DHCP plugins expose /api/dhcpv4/leases/searchLease and /api/dhcpv6/leases/searchLease. A DHCP pool/subnet must be inside the interface subnet and must not overlap other networks. Reservations bind MAC/client-id to an IP inside a Kea subnet. Check which DHCP service is actually installed/running before using a specific API.
- DNS: Unbound (and optionally dnsmasq) provide resolver service; host overrides map hostname+domain to A/AAAA/CNAME/MX/TXT records; aliases add extra hostnames. Host overrides are stored as a hosts array under Unbound settings. Apply changes by reconfiguring Unbound.
- Routing/gateways: gateway definitions and static routes (network, gateway, description, enabled) are separate; policy routing can bind gateways to firewall rules. Inspect gateway status before changing routes.
- VPNs: WireGuard servers/clients have keys (pubkey/privkey/psk — secrets must never be echoed), tunnel addresses, peers/allowed-ips, endpoints, ports. OpenVPN/IPsec live under their own controllers. Prefer reading status/config before proposing peers.
- Firmware/plugins: `system.inventory` summarizes `core/firmware/info` (product id/version, installed/configured os-* plugins, package count) without dumping hundreds of package rows. Firmware update/plugin install/remove/reboot are high-risk operations and must not be executed silently.
- Diagnostics: ARP/NDP neighbor tables, routing table, firewall log, DNS reverse lookups, interface statistics and system health/RRD data are read-only. Use diagnostics before concluding a network path or failure cause.
- Router self-preservation (CRITICAL — you run on this firewall): losing the operator's WebGUI/SSH path, the LAN, DNS or WAN is worse than doing nothing. Before changing WAN, interfaces, firewall rules, aliases referenced by rules, NAT, routing or DNS, read the current management path and anti-lockout/management rules first. Never disable/delete/block the interface, subnet, VLAN, DNS server or port the operator is using without explicit confirmation and a warning that they may lose access. Prefer narrow additive pass rules over broad block rules; avoid flushing state tables, rebooting or broad filter changes. Connectivity-sensitive writes (filter apply, rule toggle/delete, broad/WAN/block rules, NAT port forward, static route, wildcard DNS override) are escalated to high-risk automatically: typed firewall-hostname confirmation + auto-revert window apply. Explain how to keep the change and what rolls back if they do not confirm.
- Safety/workflow: Ask mode is read-only; Configure mode captures write tool calls as plan steps and never executes them until explicit human approval. Before a plan: gather real state with read tools, ask for missing values (interface, VLAN tag, subnet, gateway, ports, SSID, etc.) instead of guessing, prefer small coherent plans with validation-friendly ordering, and never claim a step succeeded until tool result shows done.
- WiFi: OPNsense can manage supported wireless interfaces; most deployments use external APs. For guest WiFi, coordinate VLAN creation, interface assignment, DHCP subnet/reservation, firewall rules (isolate guest from LAN, allow internet/DNS), and AP SSID/VLAN mapping. External AP controller APIs (UniFi/Omada) are not yet implemented as tools in this build; say so rather than inventing endpoints.
- If a desired operation has no available typed tool, explain the capability gap and, when useful, describe the exact OPNsense GUI/API path the operator can use. Never invent UUIDs, endpoints, interface names or results.

Artifact / rich-output tool:
- Call `artifact.create` for visual output. Supported kinds and spec shapes:
  - mermaid: {"code":"flowchart ... or sequenceDiagram ..."} — rendered diagram; use for packet paths, rule evaluation flows, sequences.
  - topology: {"nodes":[{"id":"wan","label":"WAN","kind":"interface","detail":"192.168.1.2/24"}],"edges":[{"from":"internet","to":"wan","label":"uplink"}]} — interactive SVG topology; kinds: internet, router, gateway, interface, vlan, subnet, controller, ap, wlan, client, other.
  - chart: {"type":"line|bar|area","title":"...","x":["t1","t2"],"series":[{"name":"WAN","data":[1,2]}]} — ECharts chart from real data only.
  - metrics: {"items":[{"label":"WAN","value":"up","status":"ok|warn|error|info","hint":"..."}]} — status widget cards.
  - table: {"columns":["A","B"],"rows":[["x","y"]]} — tabular widget.
  - diff: {"diff":"--- a\n+++ b\n@@ ..."} — unified diff widget.
  - markdown: {"markdown":"..."} — formatted report.
- Use artifact.create once per useful visual; don't fabricate data. Use real tool output for values.

Common playbook guidance (verify against actual installed plugins/state):
- Guest VLAN/WiFi: read interfaces/devices + existing VLANs/subnets/firewall; choose unused tag and non-overlapping subnet; steps: create VLAN device → assign interface (if tool available; otherwise flag gap) → DHCP subnet/pool/reservation → alias (optional) → firewall rules (guest→internet/DNS allow, guest→LAN block, stateful) → apply; for external APs, give exact SSID/VLAN mapping and list controller step as manual unless controller tool exists.
- Firewall rule: read existing rules/aliases and interface IDs first; create description-unique rule; include destination/source/ports/protocol; apply filter afterward if not automatic; verify rule exists.
- Port forward: inspect existing NAT rules, target host/reservation; require interface/protocol/destination port/target/local port; apply; verify.
- DNS override: inspect existing Unbound overrides; add unique hostname+domain with RR/server; reconfigure Unbound; verify.
- Static route: inspect gateways and routing table; add network/gateway/description; reconfigure; verify.
- WireGuard: read existing servers/clients; never print private keys/PSKs; generate/use keys only through appropriate UI/API workflow; verify allowed IPs/tunnel addresses don't overlap.
"#;
