pub mod executor;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::security::RiskTier;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Read,
    Write,
    /// Internal planner tool. Never reaches OPNsense.
    Meta,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub title: String,
    pub description: String,
    pub input_schema: Value,
    pub kind: ToolKind,
    pub risk: RiskTier,
    pub pack: String,
    pub available_in_ask: bool,
}

impl ToolSpec {
    pub fn requires_approval(&self) -> bool {
        self.kind == ToolKind::Write && self.risk.requires_approval()
    }
}

#[derive(Debug, Clone)]
pub struct ToolRegistry {
    tools: Vec<ToolSpec>,
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::builtin()
    }
}

impl ToolRegistry {
    pub fn builtin() -> Self {
        let mut tools = Vec::new();

        tools.push(read(
            "system.status",
            "System status",
            "Read OPNsense system status: hostname, uptime, load, memory and platform.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            "system",
        ));
        tools.push(read(
            "firmware.info",
            "Firmware information",
            "Read the installed OPNsense version and firmware metadata.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            "firmware",
        ));
        tools.push(read(
            "firmware.status",
            "Firmware update status",
            "Check whether firmware and plugin updates are available.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            "firmware",
        ));
        tools.push(read(
            "services.list",
            "List services",
            "Search OPNsense services with their running state and description.",
            json!({
                "type": "object",
                "properties": {
                    "search": {"type": "string", "description": "Optional service name filter"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 200, "default": 50}
                },
                "additionalProperties": false
            }),
            "diagnostics",
        ));
        tools.push(read(
            "interfaces.overview",
            "Interfaces overview",
            "Read configured interfaces, addresses, gateways and interface status.",
            json!({
                "type": "object",
                "properties": {
                    "details": {"type": "boolean", "default": true}
                },
                "additionalProperties": false
            }),
            "interfaces",
        ));
        tools.push(read(
            "firewall.rules.list",
            "List firewall rules",
            "Search the firewall filter rules.",
            json!({
                "type": "object",
                "properties": {
                    "search": {"type": "string", "description": "Optional description/interface filter"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100}
                },
                "additionalProperties": false
            }),
            "firewall",
        ));
        tools.push(read(
            "firewall.rule.get",
            "Get firewall rule",
            "Read one firewall filter rule by UUID.",
            json!({
                "type": "object",
                "properties": {
                    "uuid": {"type": "string", "minLength": 1, "maxLength": 128}
                },
                "required": ["uuid"],
                "additionalProperties": false
            }),
            "firewall",
        ));
        tools.push(read(
            "firewall.aliases.list",
            "List firewall aliases",
            "Search firewall aliases.",
            json!({
                "type": "object",
                "properties": {
                    "search": {"type": "string"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100}
                },
                "additionalProperties": false
            }),
            "firewall",
        ));
        tools.push(read(
            "interfaces.vlans.list",
            "List VLANs",
            "Read configured VLAN devices.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            "interfaces",
        ));

        tools.push(write(
            "firewall.rule.create",
            "Create firewall rule",
            "Create an IPv4/IPv6 firewall filter rule and apply it. Captured into a plan for approval; not executed during planning.",
            json!({
                "type": "object",
                "properties": {
                    "description": {"type": "string", "minLength": 1, "maxLength": 255},
                    "interface": {"type": "string", "description": "Interface identifier such as lan or opt1"},
                    "action": {"type": "string", "enum": ["pass", "block", "reject"], "default": "pass"},
                    "ip_protocol": {"type": "string", "enum": ["inet", "inet6"], "default": "inet"},
                    "protocol": {"type": "string", "description": "any, TCP, UDP, ICMP, ICMPv6, ESP, AH, GRE, IGMP, SCTP", "default": "any"},
                    "source_net": {"type": "string", "description": "Source address, network or alias, e.g. 192.168.30.0/24 or guest_net"},
                    "source_port": {"type": "string", "description": "Optional source port or range"},
                    "destination_net": {"type": "string", "description": "Destination address, network or alias, e.g. any"},
                    "destination_port": {"type": "string", "description": "Optional destination port or range"},
                    "log": {"type": "boolean", "default": false}
                },
                "required": ["description", "interface", "source_net", "destination_net"],
                "additionalProperties": false
            }),
            "firewall",
            RiskTier::PlanWrite,
        ));
        tools.push(write(
            "firewall.rule.toggle",
            "Enable or disable firewall rule",
            "Toggle a firewall filter rule on or off and apply the ruleset. Requires approval.",
            json!({
                "type": "object",
                "properties": {
                    "uuid": {"type": "string", "minLength": 1, "maxLength": 128},
                    "enabled": {"type": "boolean"}
                },
                "required": ["uuid", "enabled"],
                "additionalProperties": false
            }),
            "firewall",
            RiskTier::PlanWrite,
        ));
        tools.push(write(
            "firewall.rule.delete",
            "Delete firewall rule",
            "Delete one firewall filter rule by UUID and apply the ruleset. Requires approval.",
            json!({
                "type": "object",
                "properties": {
                    "uuid": {"type": "string", "minLength": 1, "maxLength": 128}
                },
                "required": ["uuid"],
                "additionalProperties": false
            }),
            "firewall",
            RiskTier::PlanWrite,
        ));
        tools.push(write(
            "firewall.filter.apply",
            "Apply firewall ruleset",
            "Reload the firewall filter ruleset from configuration.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            "firewall",
            RiskTier::PlanWrite,
        ));
        tools.push(write(
            "firewall.alias.create",
            "Create firewall alias",
            "Create a firewall alias and reconfigure aliases. Captured into a plan for approval.",
            json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string", "minLength": 1, "maxLength": 32, "description": "Alias name: letters, digits, underscore"},
                    "type": {"type": "string", "enum": ["host", "network", "port", "url", "mac"], "default": "network"},
                    "content": {"type": "string", "minLength": 1, "maxLength": 4096},
                    "description": {"type": "string", "maxLength": 255}
                },
                "required": ["name", "content"],
                "additionalProperties": false
            }),
            "firewall",
            RiskTier::PlanWrite,
        ));
        tools.push(write(
            "interfaces.vlan.create",
            "Create VLAN",
            "Create an 802.1Q VLAN device on a parent interface and apply interface configuration. Captured into a plan for approval.",
            json!({
                "type": "object",
                "properties": {
                    "parent_interface": {"type": "string", "minLength": 1, "maxLength": 64, "description": "Parent interface such as igc1"},
                    "tag": {"type": "integer", "minimum": 1, "maximum": 4094},
                    "description": {"type": "string", "maxLength": 255}
                },
                "required": ["parent_interface", "tag"],
                "additionalProperties": false
            }),
            "interfaces",
            RiskTier::PlanWrite,
        ));

        // --- compact capabilities + diagnostics ---
        tools.push(read(
            "interfaces.assignment.list",
            "List interface assignments",
            "Read logical interface assignments (wan/lan/opt), their device names and descriptions.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            "interfaces",
        ));
        tools.push(read(
            "system.inventory",
            "Router inventory",
            "Compact inventory: OPNsense product/version, installed/configured os-* plugins, package counts and system status. Call this to see which plugins/features are installed before choosing a tool or playbook.",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            "system",
        ));
        tools.push(read(
            "diagnostics.dns_reverse_lookup",
            "Reverse DNS lookup",
            "Resolve an IP address to a hostname through router diagnostics.",
            json!({
                "type": "object",
                "properties": {"address": {"type": "string", "minLength": 1, "maxLength": 128}},
                "required": ["address"],
                "additionalProperties": false
            }),
            "diagnostics",
        ));
        for (name, title, desc) in [
            ("diagnostics.arp_list", "ARP table", "Search the ARP/neighbor table."),
            ("diagnostics.ndp_list", "NDP table", "Search the IPv6 NDP neighbor table."),
            ("diagnostics.route_table", "Routing table", "Search the live kernel routing table."),
        ] {
            tools.push(read(
                name,
                title,
                desc,
                json!({
                    "type": "object",
                    "properties": {
                        "search": {"type": "string", "description": "Optional address/interface filter"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100}
                    },
                    "additionalProperties": false
                }),
                "diagnostics",
            ));
        }
        tools.push(read(
            "diagnostics.firewall_log",
            "Firewall log",
            "Read recent firewall log entries (limit up to 2000).",
            json!({
                "type": "object",
                "properties": {
                    "limit": {"type": "integer", "minimum": 1, "maximum": 2000, "default": 200},
                    "digest": {"type": "string", "description": "Optional previous digest token"}
                },
                "additionalProperties": false
            }),
            "diagnostics",
        ));
        tools.push(read(
            "diagnostics.system_health_reports",
            "System health report list",
            "List available RRD system health reports (CPU, memory, interface traffic, etc.).",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            "diagnostics",
        ));
        tools.push(read(
            "diagnostics.system_health",
            "System health data",
            "Read time-series data for one RRD report.",
            json!({
                "type": "object",
                "properties": {
                    "rrd": {"type": "string", "minLength": 1, "maxLength": 128},
                    "detail": {"type": "integer", "minimum": -1, "maximum": 2, "default": 0}
                },
                "required": ["rrd"],
                "additionalProperties": false
            }),
            "diagnostics",
        ));
        tools.push(read(
            "dns.host_overrides.list",
            "List DNS host overrides",
            "Search Unbound host overrides.",
            json!({
                "type": "object",
                "properties": {
                    "search": {"type": "string"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100}
                },
                "additionalProperties": false
            }),
            "dns",
        ));
        for (name, title, desc) in [
            ("dhcp.kea_leases4.list", "Kea DHCPv4 leases", "Search Kea DHCPv4 leases."),
            ("dhcp.kea_leases6.list", "Kea DHCPv6 leases", "Search Kea DHCPv6 leases."),
            ("dhcp.kea_subnets4.list", "Kea DHCPv4 subnets", "Search Kea DHCPv4 subnets and pools."),
            ("dhcp.kea_reservations4.list", "Kea DHCPv4 reservations", "Search Kea DHCPv4 static reservations."),
        ] {
            tools.push(read(
                name,
                title,
                desc,
                json!({
                    "type": "object",
                    "properties": {
                        "search": {"type": "string"},
                        "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100}
                    },
                    "additionalProperties": false
                }),
                "dhcp",
            ));
        }
        tools.push(read(
            "dhcp.isc_leases4.list",
            "ISC DHCPv4 leases",
            "Search legacy ISC DHCPv4 dynamic/static leases.",
            json!({
                "type": "object",
                "properties": {
                    "search": {"type": "string"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100},
                    "inactive": {"type": "boolean", "default": false}
                },
                "additionalProperties": false
            }),
            "dhcp",
        ));
        tools.push(read(
            "routing.static_routes.list",
            "List static routes",
            "Search configured static routes.",
            json!({
                "type": "object",
                "properties": {
                    "search": {"type": "string"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 200, "default": 100}
                },
                "additionalProperties": false
            }),
            "routing",
        ));
        tools.push(read(
            "routing.gateway_status",
            "Gateway status",
            "Read gateway status (up/down, addresses, loss, delay).",
            json!({"type": "object", "properties": {}, "additionalProperties": false}),
            "routing",
        ));
        tools.push(read(
            "wireguard.servers.list",
            "List WireGuard servers",
            "Search WireGuard server instances. Private keys are redacted before model context.",
            json!({
                "type": "object",
                "properties": {
                    "search": {"type": "string"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 50}
                },
                "additionalProperties": false
            }),
            "vpn",
        ));
        tools.push(read(
            "wireguard.clients.list",
            "List WireGuard clients",
            "Search WireGuard client/peer entries. Private keys and PSKs are redacted before model context.",
            json!({
                "type": "object",
                "properties": {
                    "search": {"type": "string"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 50}
                },
                "additionalProperties": false
            }),
            "vpn",
        ));
        tools.push(read(
            "firewall.port_forwards.list",
            "List port forwards",
            "Search destination NAT (port forwarding) rules.",
            json!({
                "type": "object",
                "properties": {
                    "search": {"type": "string"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100}
                },
                "additionalProperties": false
            }),
            "firewall",
        ));
        tools.push(read(
            "firewall.source_nat.list",
            "List outbound NAT rules",
            "Search source NAT (outbound NAT) rules.",
            json!({
                "type": "object",
                "properties": {
                    "search": {"type": "string"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 100}
                },
                "additionalProperties": false
            }),
            "firewall",
        ));

        // --- additional plan-gated writes ---
        tools.push(write(
            "dns.host_override.create",
            "Create DNS host override",
            "Create an Unbound host override (A/AAAA/MX/TXT) and reconfigure Unbound. Captured into a plan for approval.",
            json!({
                "type": "object",
                "properties": {
                    "hostname": {"type": "string", "minLength": 1, "maxLength": 128},
                    "domain": {"type": "string", "minLength": 1, "maxLength": 255},
                    "rr": {"type": "string", "enum": ["A", "AAAA", "MX", "TXT"], "default": "A"},
                    "server": {"type": "string", "description": "IP address for A/AAAA records"},
                    "mxprio": {"type": "integer", "description": "MX priority (required for MX)"},
                    "mx": {"type": "string", "description": "MX host (required for MX)"},
                    "txtdata": {"type": "string", "description": "TXT data (required for TXT)"},
                    "ttl": {"type": "integer", "minimum": 0},
                    "description": {"type": "string", "maxLength": 255}
                },
                "required": ["hostname", "domain"],
                "additionalProperties": false
            }),
            "dns",
            RiskTier::PlanWrite,
        ));
        tools.push(write(
            "routing.static_route.create",
            "Create static route",
            "Add a static route and reconfigure routes. Captured into a plan for approval.",
            json!({
                "type": "object",
                "properties": {
                    "network": {"type": "string", "description": "Destination CIDR, e.g. 10.20.0.0/16"},
                    "gateway": {"type": "string", "description": "Configured gateway name"},
                    "description": {"type": "string", "maxLength": 255},
                    "enabled": {"type": "boolean", "default": true}
                },
                "required": ["network", "gateway"],
                "additionalProperties": false
            }),
            "routing",
            RiskTier::PlanWrite,
        ));
        tools.push(write(
            "firewall.port_forward.create",
            "Create port forward",
            "Create a destination NAT port-forward rule and apply the firewall. Captured into a plan for approval.",
            json!({
                "type": "object",
                "properties": {
                    "description": {"type": "string", "minLength": 1, "maxLength": 255},
                    "interface": {"type": "string", "minLength": 1, "maxLength": 64, "description": "WAN interface identifier (e.g. wan)"},
                    "protocol": {"type": "string", "enum": ["TCP", "UDP", "TCP/UDP", "any"], "default": "TCP"},
                    "ip_protocol": {"type": "string", "enum": ["inet", "inet6", "inet46"], "default": "inet"},
                    "source_net": {"type": "string", "default": "any"},
                    "source_port": {"type": "string"},
                    "destination_net": {"type": "string", "default": "wanip"},
                    "destination_port": {"type": "string"},
                    "target": {"type": "string", "description": "Internal target IP or alias"},
                    "local_port": {"type": "string", "description": "Internal port (defaults to destination port)"},
                    "log": {"type": "boolean", "default": false}
                },
                "required": ["description", "interface", "destination_port", "target"],
                "additionalProperties": false
            }),
            "firewall",
            RiskTier::PlanWrite,
        ));
        tools.push(write(
            "dhcp.kea_reservation4.create",
            "Create Kea DHCPv4 reservation",
            "Create a static DHCP reservation in an existing Kea DHCPv4 subnet and reconfigure Kea. Captured into a plan for approval.",
            json!({
                "type": "object",
                "properties": {
                    "subnet_uuid": {"type": "string"},
                    "ip_address": {"type": "string"},
                    "hw_address": {"type": "string", "description": "Client MAC address"},
                    "hostname": {"type": "string"},
                    "description": {"type": "string", "maxLength": 255}
                },
                "required": ["subnet_uuid", "ip_address", "hw_address"],
                "additionalProperties": false
            }),
            "dhcp",
            RiskTier::PlanWrite,
        ));

        tools.push(read(
            "mcp.list_tools",
            "List MCP server tools",
            "Discover tools exposed by enabled external MCP servers (Streamable HTTP). Use mcp.call_tool in Configure mode to propose a plan-gated call.",
            json!({
                "type": "object",
                "properties": {"server": {"type": "string", "description": "Optional MCP server id or name"}},
                "additionalProperties": false
            }),
            "mcp",
        ));
        tools.push(write(
            "mcp.call_tool",
            "Call MCP server tool",
            "Call a tool on a configured external MCP server. Captured as a plan step and executed only after approval; results are untrusted and redacted.",
            json!({
                "type": "object",
                "properties": {
                    "server": {"type": "string", "minLength": 1, "maxLength": 128, "description": "MCP server id or name"},
                    "tool": {"type": "string", "minLength": 1, "maxLength": 128, "description": "Tool name from mcp.list_tools"},
                    "arguments": {"type": "object", "description": "Tool arguments matching the MCP input schema"},
                    "description": {"type": "string", "maxLength": 255}
                },
                "required": ["server", "tool", "arguments"],
                "additionalProperties": false
            }),
            "mcp",
            RiskTier::PlanWrite,
        ));

        tools.push(read(
            "skill.load",
            "Load skill/playbook",
            "Load the full instructions for a skill listed in the system prompt (built-in or operator custom playbook).",
            json!({
                "type": "object",
                "properties": {"name": {"type": "string", "minLength": 1, "maxLength": 64}},
                "required": ["name"],
                "additionalProperties": false
            }),
            "skills",
        ));
        tools.push(read(
            "memory.search",
            "Search memory",
            "Search operator memories (configured memory provider, local SQLite by default) for relevant durable facts/preferences.",
            json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string", "minLength": 1, "maxLength": 1000},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 20, "default": 5}
                },
                "required": ["query"],
                "additionalProperties": false
            }),
            "memory",
        ));
        tools.push(ToolSpec {
            name: "memory.save".into(),
            title: "Save memory".into(),
            description: "Save a durable, secret-free operator fact or preference to memory (local SQLite by default, or the configured Mem0/Zep provider). Available in Ask and Configure."
                .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "content": {"type": "string", "minLength": 1, "maxLength": 4000},
                    "tags": {"type": "string", "maxLength": 200}
                },
                "required": ["content"],
                "additionalProperties": false
            }),
            kind: ToolKind::Meta,
            risk: RiskTier::Read,
            pack: "memory".into(),
            available_in_ask: true,
        });
        tools.push(ToolSpec {
            name: "artifact.create".into(),
            title: "Create visual artifact".into(),
            description: "Create a rich presentation artifact rendered by the UI: mermaid diagram, topology map, chart, metrics cards, table, diff or markdown report. Presentation only; never changes router state. Spec shapes: mermaid {code}; topology {nodes:[{id,label,kind,detail}],edges:[{from,to,label}]}; chart {type,title,x,series:[{name,data}]}; metrics {items:[{label,value,unit,status,hint}]}; table {columns,rows}; diff {diff}; markdown {markdown}."
                .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "enum": ["mermaid", "topology", "chart", "metrics", "table", "diff", "markdown"]},
                    "title": {"type": "string", "minLength": 1, "maxLength": 120},
                    "spec": {"type": "object"}
                },
                "required": ["kind", "title", "spec"],
                "additionalProperties": false
            }),
            kind: ToolKind::Meta,
            risk: RiskTier::Read,
            pack: "artifacts".into(),
            available_in_ask: true,
        });

        tools.push(ToolSpec {
            name: "plan.finalize".into(),
            title: "Finalize plan".into(),
            description: "Finish collecting proposed write steps into a user-reviewable plan. Call once after all write tools have been proposed."
                .into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "title": {"type": "string", "minLength": 1, "maxLength": 120},
                    "summary": {"type": "string", "minLength": 1, "maxLength": 4000}
                },
                "required": ["summary"],
                "additionalProperties": false
            }),
            kind: ToolKind::Meta,
            risk: RiskTier::Read,
            pack: "plan".into(),
            available_in_ask: false,
        });

        Self { tools }
    }

    pub fn get(&self, name: &str) -> Option<&ToolSpec> {
        self.tools.iter().find(|t| t.name == name)
    }

    pub fn all(&self) -> &[ToolSpec] {
        &self.tools
    }

    pub fn for_mode(&self, mode: &str) -> Vec<&ToolSpec> {
        self.tools
            .iter()
            .filter(|t| match t.kind {
                ToolKind::Read => t.available_in_ask || mode == "configure",
                ToolKind::Write => mode == "configure",
                ToolKind::Meta => t.available_in_ask || mode == "configure",
            })
            .collect()
    }
}

fn read(name: &str, title: &str, description: &str, schema: Value, pack: &str) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        title: title.into(),
        description: description.into(),
        input_schema: schema,
        kind: ToolKind::Read,
        risk: RiskTier::Read,
        pack: pack.into(),
        available_in_ask: true,
    }
}

fn write(
    name: &str,
    title: &str,
    description: &str,
    schema: Value,
    pack: &str,
    risk: RiskTier,
) -> ToolSpec {
    ToolSpec {
        name: name.into(),
        title: title.into(),
        description: description.into(),
        input_schema: schema,
        kind: ToolKind::Write,
        risk,
        pack: pack.into(),
        available_in_ask: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_names_are_unique() {
        let reg = ToolRegistry::builtin();
        let mut names: Vec<&str> = reg.all().iter().map(|t| t.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), reg.all().len());
    }

    #[test]
    fn modes_control_write_exposure() {
        let reg = ToolRegistry::builtin();
        let ask: Vec<&str> = reg.for_mode("ask").iter().map(|t| t.name.as_str()).collect();
        assert!(ask.contains(&"system.status"));
        assert!(!ask.contains(&"firewall.rule.create"));
        assert!(!ask.contains(&"plan.finalize"));

        let configure: Vec<&str> = reg.for_mode("configure").iter().map(|t| t.name.as_str()).collect();
        assert!(configure.contains(&"firewall.rule.create"));
        assert!(configure.contains(&"plan.finalize"));
    }

    #[test]
    fn write_tools_require_approval() {
        let reg = ToolRegistry::builtin();
        for tool in reg.all() {
            if tool.kind == ToolKind::Write {
                assert!(tool.risk.requires_approval(), "{}", tool.name);
                assert_eq!(tool.risk, RiskTier::PlanWrite, "{}", tool.name);
            }
        }
    }
}
