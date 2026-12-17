use regex::Regex;
use serde_json::{json, Map, Value};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::OnceLock;

use crate::opnsense::OpnsenseApi;
use crate::security::redact_json_owned;
use crate::tools::{ToolKind, ToolSpec};

const RULE_ACTIONS: &[&str] = &["pass", "block", "reject"];
const RULE_PROTOCOLS: &[&str] = &[
    "any", "TCP", "UDP", "ICMP", "ICMPv6", "ESP", "AH", "GRE", "IGMP", "SCTP",
];
const ALIAS_TYPES: &[&str] = &["host", "network", "port", "url", "mac"];

fn alias_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9_]{1,32}$").expect("alias regex"))
}

fn uuid_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // OPNsense UUIDs are hex+dash; reject path traversal segments such as ".."
    // even though callers only build fixed endpoint prefixes.
    RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$").expect("uuid regex"))
}

fn mac_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([0-9A-Fa-f]{2}:){5}[0-9A-Fa-f]{2}$").expect("mac regex"))
}

fn text_ok_strict(args: &Value, key: &str, required: bool, max: usize) -> bool {
    // Like text_arg_ok but rejects secret placeholders for identifiers such as
    // hostname/domain/interface that should be literal validated values.
    match args.get(key) {
        None => !required,
        Some(Value::String(s)) => {
            let t = s.trim();
            (!required || !t.is_empty()) && s.len() <= max && !t.chars().any(|c| c.is_whitespace() && key != "description")
        }
        Some(Value::Null) if !required => true,
        _ => false,
    }
}

fn valid_cidr(value: &str) -> bool {
    let Some((addr, prefix)) = value.split_once('/') else {
        return false;
    };
    let Ok(ip) = addr.parse::<IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix.parse::<u8>() else {
        return false;
    };
    match ip {
        IpAddr::V4(_) => prefix <= 32,
        IpAddr::V6(_) => prefix <= 128,
    }
}

fn grid_query(args: &Value, default_limit: u64, max_limit: u64) -> Value {
    let search = str_arg(args, "search").unwrap_or("");
    let limit = args
        .get("limit")
        .and_then(|v| v.as_u64())
        .unwrap_or(default_limit)
        .clamp(1, max_limit);
    json!({
        "current": 1,
        "rowCount": limit,
        "searchPhrase": search
    })
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.trim())
}

fn bool_arg(args: &Value, key: &str) -> Option<bool> {
    args.get(key).and_then(|v| v.as_bool())
}

/// True when the value is a `{"$secret": {"key": ...}}` placeholder. Secret
/// values are collected separately by the plan engine and never enter the
/// model context; validation must still accept them where a string is expected.
fn is_secret_placeholder(value: Option<&Value>) -> bool {
    value
        .and_then(|v| v.get("$secret"))
        .and_then(|s| s.get("key"))
        .and_then(|k| k.as_str())
        .is_some()
}

/// Validate a text field, accepting a secret placeholder as a valid string.
fn text_arg_ok(args: &Value, key: &str, required: bool, min: usize, max: usize) -> bool {
    match args.get(key) {
        None => !required,
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            trimmed.len() >= min && s.len() <= max
        }
        Some(v) if is_secret_placeholder(Some(v)) => true,
        Some(Value::Null) if !required => true,
        _ => false,
    }
}

fn preview_field(args: &Value, key: &str) -> Value {
    match args.get(key) {
        Some(Value::String(s)) => json!(s),
        Some(v) if is_secret_placeholder(Some(v)) => {
            let label = v
                .get("$secret")
                .and_then(|s| s.get("label"))
                .and_then(|l| l.as_str())
                .or_else(|| v.get("$secret").and_then(|s| s.get("key")).and_then(|k| k.as_str()))
                .unwrap_or("secret");
            json!(format!("<secret: {label}>"))
        }
        Some(other) => other.clone(),
        None => Value::Null,
    }
}

/// Validate write arguments before they can be proposed as a plan step.
pub fn validate_write(spec: &ToolSpec, args: &Value) -> Result<(), String> {
    if spec.kind != ToolKind::Write {
        return Ok(());
    }
    if spec.risk == crate::security::RiskTier::Forbidden {
        return Err("this tool is forbidden".into());
    }
    let obj = args
        .as_object()
        .ok_or_else(|| "tool arguments must be a JSON object".to_string())?;
    match spec.name.as_str() {
        "firewall.rule.create" => {
            if !text_arg_ok(args, "description", true, 1, 255) {
                return Err("description is required (1-255 characters)".into());
            }
            for key in ["interface", "source_net", "destination_net"] {
                if !text_arg_ok(args, key, true, 1, 255) {
                    return Err(format!("{key} is required (1-255 characters)"));
                }
            }
            let action = str_arg(args, "action").unwrap_or("pass");
            if !RULE_ACTIONS.contains(&action) {
                return Err(format!("action must be one of {}", RULE_ACTIONS.join(", ")));
            }
            let protocol = str_arg(args, "protocol").unwrap_or("any");
            if !RULE_PROTOCOLS
                .iter()
                .any(|p| p.eq_ignore_ascii_case(protocol))
            {
                return Err(format!("protocol must be one of {}", RULE_PROTOCOLS.join(", ")));
            }
            let ip_protocol = str_arg(args, "ip_protocol").unwrap_or("inet");
            if ip_protocol != "inet" && ip_protocol != "inet6" {
                return Err("ip_protocol must be inet or inet6".into());
            }
            for port_key in ["source_port", "destination_port"] {
                if !text_arg_ok(args, port_key, false, 1, 32) {
                    return Err(format!("{port_key} must be a short port/range string"));
                }
            }
        }
        "firewall.rule.toggle" => {
            let uuid = str_arg(args, "uuid").unwrap_or("");
            if !uuid_re().is_match(uuid) {
                return Err("uuid is required and must be a simple identifier".into());
            }
            if obj.get("enabled").and_then(|v| v.as_bool()).is_none() {
                return Err("enabled is required and must be boolean".into());
            }
        }
        "firewall.rule.delete" => {
            let uuid = str_arg(args, "uuid").unwrap_or("");
            if !uuid_re().is_match(uuid) {
                return Err("uuid is required and must be a simple identifier".into());
            }
        }
        "firewall.filter.apply" => {}
        "firewall.alias.create" => {
            let name = str_arg(args, "name").unwrap_or("");
            if !alias_name_re().is_match(name) {
                return Err("alias name must be 1-32 letters, digits or underscores".into());
            }
            let kind = str_arg(args, "type").unwrap_or("network");
            if !ALIAS_TYPES.contains(&kind) {
                return Err(format!("alias type must be one of {}", ALIAS_TYPES.join(", ")));
            }
            if !text_arg_ok(args, "content", true, 1, 4096) {
                return Err("alias content is required (1-4096 characters)".into());
            }
            if !text_arg_ok(args, "description", false, 0, 255) {
                return Err("description is too long".into());
            }
        }
        "interfaces.vlan.create" => {
            if !text_arg_ok(args, "parent_interface", true, 1, 64) {
                return Err("parent_interface is required".into());
            }
            let tag = obj.get("tag").and_then(|v| v.as_i64()).unwrap_or(0);
            if !(1..=4094).contains(&tag) {
                return Err("VLAN tag must be between 1 and 4094".into());
            }
            if !text_arg_ok(args, "description", false, 0, 255) {
                return Err("description is too long".into());
            }
        }
        "dns.host_override.create" => {
            if !text_ok_strict(args, "hostname", true, 128) || str_arg(args, "hostname").unwrap_or("").is_empty() {
                return Err("hostname is required (no spaces, max 128 chars)".into());
            }
            if !text_ok_strict(args, "domain", true, 255) || str_arg(args, "domain").unwrap_or("").is_empty() {
                return Err("domain is required (no spaces, max 255 chars)".into());
            }
            let rr = str_arg(args, "rr").unwrap_or("A");
            if !matches!(rr, "A" | "AAAA" | "MX" | "TXT") {
                return Err("rr must be one of A, AAAA, MX, TXT".into());
            }
            match rr {
                "A" => {
                    let server = str_arg(args, "server").unwrap_or("");
                    if server.parse::<std::net::Ipv4Addr>().is_err() {
                        return Err("server must be an IPv4 address for rr=A".into());
                    }
                }
                "AAAA" => {
                    let server = str_arg(args, "server").unwrap_or("");
                    if !matches!(server.parse::<IpAddr>(), Ok(IpAddr::V6(_))) {
                        return Err("server must be an IPv6 address for rr=AAAA".into());
                    }
                }
                "MX" => {
                    if args.get("mxprio").and_then(|v| v.as_i64()).is_none() {
                        return Err("mxprio is required for rr=MX".into());
                    }
                    if !text_ok_strict(args, "mx", true, 255) {
                        return Err("mx is required for rr=MX".into());
                    }
                }
                "TXT" => {
                    let txt = str_arg(args, "txtdata").unwrap_or("");
                    if txt.is_empty() || txt.len() > 255 {
                        return Err("txtdata is required (1-255 chars) for rr=TXT".into());
                    }
                }
                _ => {}
            }
            if let Some(ttl) = args.get("ttl").and_then(|v| v.as_i64()) {
                if ttl < 0 || ttl > 2_147_483_647 {
                    return Err("ttl must be between 0 and 2147483647".into());
                }
            }
            if !text_arg_ok(args, "description", false, 0, 255) {
                return Err("description is too long".into());
            }
        }
        "routing.static_route.create" => {
            let network = str_arg(args, "network").unwrap_or("");
            if !valid_cidr(network) {
                return Err("network must be a valid CIDR such as 10.20.0.0/16".into());
            }
            if !text_ok_strict(args, "gateway", true, 128) {
                return Err("gateway is required".into());
            }
            if !text_arg_ok(args, "description", false, 0, 255) {
                return Err("description is too long".into());
            }
        }
        "firewall.port_forward.create" => {
            if !text_arg_ok(args, "description", true, 1, 255) {
                return Err("description is required (1-255 characters)".into());
            }
            if !text_ok_strict(args, "interface", true, 64) {
                return Err("interface is required".into());
            }
            let protocol = str_arg(args, "protocol").unwrap_or("TCP");
            if !matches!(protocol, "TCP" | "UDP" | "TCP/UDP" | "any") {
                return Err("protocol must be TCP, UDP, TCP/UDP or any".into());
            }
            let ipp = str_arg(args, "ip_protocol").unwrap_or("inet");
            if !matches!(ipp, "inet" | "inet6" | "inet46") {
                return Err("ip_protocol must be inet, inet6 or inet46".into());
            }
            for key in ["source_net", "destination_net", "destination_port", "target"] {
                let required = key != "source_net" && key != "destination_net";
                if !text_arg_ok(args, key, required, 1, 255) {
                    return Err(format!("{key} is required/invalid"));
                }
            }
            for key in ["source_port", "local_port"] {
                if !text_arg_ok(args, key, false, 1, 64) {
                    return Err(format!("{key} is invalid"));
                }
            }
        }
        "dhcp.kea_reservation4.create" => {
            let subnet = str_arg(args, "subnet_uuid").unwrap_or("");
            if !uuid_re().is_match(subnet) {
                return Err("subnet_uuid is required and must be a UUID".into());
            }
            let ip = str_arg(args, "ip_address").unwrap_or("");
            if ip.parse::<Ipv4Addr>().is_err() {
                return Err("ip_address must be a valid IPv4 address".into());
            }
            let mac = str_arg(args, "hw_address").unwrap_or("");
            if !mac_re().is_match(mac) {
                return Err("hw_address must be a MAC address like aa:bb:cc:dd:ee:ff".into());
            }
            if !text_ok_strict(args, "hostname", false, 128) {
                return Err("hostname is invalid".into());
            }
            if !text_arg_ok(args, "description", false, 0, 255) {
                return Err("description is too long".into());
            }
        }
        "mcp.call_tool" => {
            if !text_ok_strict(args, "server", true, 128) {
                return Err("server is required".into());
            }
            if !text_ok_strict(args, "tool", true, 128) {
                return Err("tool is required".into());
            }
            if !args.get("arguments").map(|v| v.is_object()).unwrap_or(false) {
                return Err("arguments is required and must be a JSON object".into());
            }
            if !text_arg_ok(args, "description", false, 0, 255) {
                return Err("description is too long".into());
            }
        }
        other => return Err(format!("unhandled write tool {other}")),
    }
    Ok(())
}

pub fn default_step_title(spec: &ToolSpec, args: &Value) -> String {
    match spec.name.as_str() {
        "firewall.rule.create" => format!(
            "Create firewall rule: {}",
            str_arg(args, "description").unwrap_or("(unnamed)")
        ),
        "firewall.rule.toggle" => {
            let state = if bool_arg(args, "enabled").unwrap_or(false) {
                "enable"
            } else {
                "disable"
            };
            format!("{state} firewall rule {}", str_arg(args, "uuid").unwrap_or(""))
        }
        "firewall.rule.delete" => format!(
            "Delete firewall rule {}",
            str_arg(args, "uuid").unwrap_or("")
        ),
        "firewall.filter.apply" => "Apply firewall ruleset".into(),
        "firewall.alias.create" => format!(
            "Create alias {} ({})",
            str_arg(args, "name").unwrap_or(""),
            str_arg(args, "type").unwrap_or("network")
        ),
        "interfaces.vlan.create" => format!(
            "Create VLAN {} on {}",
            args.get("tag").and_then(|v| v.as_i64()).unwrap_or(0),
            str_arg(args, "parent_interface").unwrap_or("")
        ),
        "dns.host_override.create" => format!(
            "Create DNS {} override {}.{}",
            str_arg(args, "rr").unwrap_or("A"),
            str_arg(args, "hostname").unwrap_or(""),
            str_arg(args, "domain").unwrap_or("")
        ),
        "routing.static_route.create" => format!(
            "Create static route {} via {}",
            str_arg(args, "network").unwrap_or(""),
            str_arg(args, "gateway").unwrap_or("")
        ),
        "firewall.port_forward.create" => format!(
            "Create port forward {} -> {}:{}",
            str_arg(args, "destination_port").unwrap_or(""),
            str_arg(args, "target").unwrap_or(""),
            str_arg(args, "local_port")
                .or_else(|| str_arg(args, "destination_port"))
                .unwrap_or("")
        ),
        "dhcp.kea_reservation4.create" => format!(
            "Reserve DHCP {} for {}",
            str_arg(args, "ip_address").unwrap_or(""),
            str_arg(args, "hw_address").unwrap_or("")
        ),
        "mcp.call_tool" => format!(
            "Call MCP {}/{}",
            str_arg(args, "server").unwrap_or(""),
            str_arg(args, "tool").unwrap_or("")
        ),
        _ => spec.title.clone(),
    }
}

fn require_uuid(args: &Value) -> Result<String, String> {
    let uuid = str_arg(args, "uuid").unwrap_or("");
    if uuid.is_empty() || uuid.contains('/') {
        return Err("uuid is required".into());
    }
    Ok(uuid.to_string())
}

/// Read-only tools map to OPNsense API calls. Every result is redacted by the
/// caller before entering the model context.
pub async fn execute_read(
    spec: &ToolSpec,
    args: &Value,
    api: &dyn OpnsenseApi,
) -> Result<Value, String> {
    match spec.name.as_str() {
        "system.status" => api
            .get("core/system/status", None)
            .await
            .map_err(|e| e.to_string()),
        "firmware.info" => api
            .get("core/firmware/info", None)
            .await
            .map_err(|e| e.to_string()),
        "firmware.status" => api
            .post("core/firmware/status", &json!({}))
            .await
            .map_err(|e| e.to_string()),
        "services.list" => {
            let search = str_arg(args, "search").unwrap_or("");
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(50)
                .clamp(1, 200);
            api.post(
                "core/service/search",
                &json!({
                    "current": 1,
                    "rowCount": limit,
                    "sort": {},
                    "searchPhrase": search
                }),
            )
            .await
            .map_err(|e| e.to_string())
        }
        "interfaces.overview" => {
            let details = bool_arg(args, "details").unwrap_or(true);
            api.get(
                "interfaces/overview/interfacesInfo",
                Some(&json!({ "details": details })),
            )
            .await
            .map_err(|e| e.to_string())
        }
        "firewall.rules.list" => {
            let search = str_arg(args, "search").unwrap_or("");
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(100)
                .clamp(1, 500);
            api.get(
                "firewall/filter/searchRule",
                Some(&json!({
                    "current": 1,
                    "rowCount": limit,
                    "searchPhrase": search
                })),
            )
            .await
            .map_err(|e| e.to_string())
        }
        "firewall.rule.get" => {
            let uuid = require_uuid(args)?;
            api.get(&format!("firewall/filter/getRule/{uuid}"), None)
                .await
                .map_err(|e| e.to_string())
        }
        "firewall.aliases.list" => {
            let search = str_arg(args, "search").unwrap_or("");
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(100)
                .clamp(1, 500);
            api.get(
                "firewall/alias/searchItem",
                Some(&json!({
                    "current": 1,
                    "rowCount": limit,
                    "searchPhrase": search
                })),
            )
            .await
            .map_err(|e| e.to_string())
        }
        "interfaces.vlans.list" => api
            .get("interfaces/vlan_settings/searchItem", None)
            .await
            .map_err(|e| e.to_string()),
        "interfaces.assignment.list" => api
            .get("interfaces/assignment/get", None)
            .await
            .map_err(|e| e.to_string()),
        "system.inventory" => {
            let fw = api
                .get("core/firmware/info", None)
                .await
                .map_err(|e| e.to_string())?;
            let status = api.get("core/system/status", None).await.ok();
            Ok(build_inventory(&fw, status.as_ref()))
        }
        "diagnostics.dns_reverse_lookup" => {
            let address = str_arg(args, "address").unwrap_or("");
            if address.is_empty() || address.len() > 128 {
                return Err("address is required (1-128 chars)".into());
            }
            api.get(
                "diagnostics/dns/reverseLookup",
                Some(&json!({"address": address})),
            )
            .await
            .map_err(|e| e.to_string())
        }
        "diagnostics.arp_list" => api
            .get(
                "diagnostics/interface/searchArp",
                Some(&grid_query(args, 100, 500)),
            )
            .await
            .map_err(|e| e.to_string()),
        "diagnostics.ndp_list" => api
            .get(
                "diagnostics/interface/searchNdp",
                Some(&grid_query(args, 100, 500)),
            )
            .await
            .map_err(|e| e.to_string()),
        "diagnostics.route_table" => api
            .get(
                "diagnostics/interface/searchRoutes",
                Some(&grid_query(args, 100, 500)),
            )
            .await
            .map_err(|e| e.to_string()),
        "diagnostics.firewall_log" => {
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(200)
                .clamp(1, 2000);
            let mut query = Map::new();
            query.insert("limit".into(), json!(limit));
            if let Some(digest) = str_arg(args, "digest").filter(|d| !d.is_empty()) {
                if digest.len() > 128 {
                    return Err("digest is too long".into());
                }
                query.insert("digest".into(), json!(digest));
            }
            api.get("diagnostics/firewall/log", Some(&Value::Object(query)))
                .await
                .map_err(|e| e.to_string())
        }
        "diagnostics.system_health_reports" => api
            .get("diagnostics/systemhealth/getRrdList", None)
            .await
            .map_err(|e| e.to_string()),
        "diagnostics.system_health" => {
            let rrd = str_arg(args, "rrd").unwrap_or("");
            if rrd.is_empty() || rrd.len() > 128 {
                return Err("rrd report name is required (1-128 chars)".into());
            }
            let detail = args
                .get("detail")
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                .clamp(-1, 2);
            api.get(
                "diagnostics/systemhealth/getSystemHealth",
                Some(&json!({"rrd": rrd, "detail": detail})),
            )
            .await
            .map_err(|e| e.to_string())
        }
        "dns.host_overrides.list" => api
            .get(
                "unbound/settings/searchHostOverride",
                Some(&grid_query(args, 100, 500)),
            )
            .await
            .map_err(|e| e.to_string()),
        "dhcp.kea_leases4.list" => api
            .get("kea/leases4/search", Some(&grid_query(args, 100, 500)))
            .await
            .map_err(|e| e.to_string()),
        "dhcp.kea_leases6.list" => api
            .get("kea/leases6/search", Some(&grid_query(args, 100, 500)))
            .await
            .map_err(|e| e.to_string()),
        "dhcp.kea_subnets4.list" => api
            .get(
                "kea/dhcpv4/searchSubnet",
                Some(&grid_query(args, 100, 500)),
            )
            .await
            .map_err(|e| e.to_string()),
        "dhcp.kea_reservations4.list" => api
            .get(
                "kea/dhcpv4/searchReservation",
                Some(&grid_query(args, 100, 500)),
            )
            .await
            .map_err(|e| e.to_string()),
        "dhcp.isc_leases4.list" => {
            let mut query = grid_query(args, 100, 500)
                .as_object()
                .cloned()
                .unwrap_or_default();
            query.insert(
                "inactive".into(),
                json!(if bool_arg(args, "inactive").unwrap_or(false) {
                    "1"
                } else {
                    "0"
                }),
            );
            api.get("dhcpv4/leases/searchLease", Some(&Value::Object(query)))
                .await
                .map_err(|e| e.to_string())
        }
        "routing.static_routes.list" => api
            .get(
                "routes/routes/searchroute",
                Some(&grid_query(args, 100, 200)),
            )
            .await
            .map_err(|e| e.to_string()),
        "routing.gateway_status" => api
            .get("routes/gateway/status", None)
            .await
            .map_err(|e| e.to_string()),
        "wireguard.servers.list" => api
            .get(
                "wireguard/server/searchServer",
                Some(&grid_query(args, 50, 100)),
            )
            .await
            .map_err(|e| e.to_string()),
        "wireguard.clients.list" => api
            .get(
                "wireguard/client/searchClient",
                Some(&grid_query(args, 50, 100)),
            )
            .await
            .map_err(|e| e.to_string()),
        "firewall.port_forwards.list" => api
            .get(
                "firewall/d_nat/searchRule",
                Some(&grid_query(args, 100, 500)),
            )
            .await
            .map_err(|e| e.to_string()),
        "firewall.source_nat.list" => api
            .get(
                "firewall/source_nat/searchRule",
                Some(&grid_query(args, 100, 500)),
            )
            .await
            .map_err(|e| e.to_string()),
        other => Err(format!("unhandled read tool {other}")),
    }
}

fn flag_true(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        Some(Value::String(s)) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"),
        _ => false,
    }
}

/// Summarize `core/firmware/info` so the model learns installed/configured
/// plugins without receiving hundreds of package rows.
fn build_inventory(fw: &Value, status: Option<&Value>) -> Value {
    let product_id = fw
        .get("product_id")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let product_version = fw
        .get("product_version")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let plugins_arr = fw.get("plugin").and_then(|v| v.as_array());
    let available_plugins = plugins_arr.map(|a| a.len()).unwrap_or(0);
    let mut installed_plugins = 0usize;
    let mut configured_plugins = 0usize;
    let mut plugins: Vec<Value> = Vec::new();
    if let Some(arr) = plugins_arr {
        for p in arr {
            let installed = flag_true(p.get("installed"));
            let configured = flag_true(p.get("configured"));
            if installed {
                installed_plugins += 1;
            }
            if configured {
                configured_plugins += 1;
            }
            if installed || configured {
                plugins.push(json!({
                    "name": p.get("name").and_then(|v| v.as_str()).unwrap_or("unknown"),
                    "version": p.get("version").and_then(|v| v.as_str()).unwrap_or("unknown"),
                    "installed": installed,
                    "configured": configured,
                    "comment": p.get("comment").and_then(|v| v.as_str()).unwrap_or(""),
                    "tier": p.get("tier").and_then(|v| v.as_str()).unwrap_or("")
                }));
            }
        }
    }
    let packages = fw.get("package").and_then(|v| v.as_array());
    let installed_packages = packages
        .map(|arr| {
            arr.iter()
                .filter(|p| flag_true(p.get("installed")))
                .count()
        })
        .unwrap_or(0);
    let changelogs: Vec<Value> = fw
        .get("changelog")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .take(5)
                .map(|c| {
                    json!({
                        "version": c.get("version").cloned().unwrap_or(Value::Null),
                        "date": c.get("date").cloned().unwrap_or(Value::Null)
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "product_id": product_id,
        "product_version": product_version,
        "installed_plugin_count": installed_plugins,
        "configured_plugin_count": configured_plugins,
        "available_plugin_count": available_plugins,
        "plugins": plugins,
        "packages": {
            "total": packages.map(|a| a.len()).unwrap_or(0),
            "installed": installed_packages
        },
        "latest_changelogs": changelogs,
        "product": fw.get("product").cloned().unwrap_or(Value::Null),
        "system_status": status.cloned().unwrap_or(Value::Null)
    })
}

/// Read current state where useful and describe the change without applying it.
pub async fn preview_write(
    spec: &ToolSpec,
    args: &Value,
    api: &dyn OpnsenseApi,
) -> Result<Value, String> {
    validate_write(spec, args)?;
    match spec.name.as_str() {
        "firewall.rule.create" => {
            let description = str_arg(args, "description").unwrap_or("");
            let existing = api
                .get(
                    "firewall/filter/searchRule",
                    Some(&json!({
                        "current": 1,
                        "rowCount": 5,
                        "searchPhrase": description
                    })),
                )
                .await
                .ok();
            if let Some(existing) = existing {
                if let Some(rows) = existing.get("rows").and_then(|v| v.as_array()) {
                    if rows
                        .iter()
                        .any(|r| r.get("description").and_then(|v| v.as_str()) == Some(description))
                    {
                        return Err(format!(
                            "a firewall rule with description '{description}' already exists"
                        ));
                    }
                }
            }
            Ok(json!({
                "kind": "create",
                "resource": "firewall rule",
                "fields": {
                    "description": description,
                    "interface": str_arg(args, "interface"),
                    "action": str_arg(args, "action").unwrap_or("pass"),
                    "ip_protocol": str_arg(args, "ip_protocol").unwrap_or("inet"),
                    "protocol": str_arg(args, "protocol").unwrap_or("any"),
                    "source_net": str_arg(args, "source_net"),
                    "source_port": str_arg(args, "source_port"),
                    "destination_net": str_arg(args, "destination_net"),
                    "destination_port": str_arg(args, "destination_port"),
                    "log": bool_arg(args, "log").unwrap_or(false),
                },
                "reload": "firewall filter",
                "steps_summary": ["Add filter rule", "Apply firewall ruleset"]
            }))
        }
        "firewall.rule.toggle" => {
            let uuid = require_uuid(args)?;
            let before = api
                .get(&format!("firewall/filter/getRule/{uuid}"), None)
                .await
                .ok();
            Ok(json!({
                "kind": "update",
                "resource": "firewall rule",
                "uuid": uuid,
                "before": before,
                "enabled": bool_arg(args, "enabled").unwrap_or(false),
                "reload": "firewall filter"
            }))
        }
        "firewall.rule.delete" => {
            let uuid = require_uuid(args)?;
            let before = api
                .get(&format!("firewall/filter/getRule/{uuid}"), None)
                .await
                .ok();
            Ok(json!({
                "kind": "delete",
                "resource": "firewall rule",
                "uuid": uuid,
                "before": before,
                "reload": "firewall filter"
            }))
        }
        "firewall.filter.apply" => Ok(json!({
            "kind": "reload",
            "resource": "firewall filter",
            "reload": "firewall filter"
        })),
        "firewall.alias.create" => Ok(json!({
            "kind": "create",
            "resource": "firewall alias",
            "fields": {
                "name": preview_field(args, "name"),
                "type": str_arg(args, "type").unwrap_or("network"),
                "content": preview_field(args, "content"),
                "description": preview_field(args, "description"),
            },
            "reload": "aliases"
        })),
        "interfaces.vlan.create" => Ok(json!({
            "kind": "create",
            "resource": "VLAN interface",
            "fields": {
                "parent_interface": preview_field(args, "parent_interface"),
                "tag": args.get("tag").and_then(|v| v.as_i64()),
                "description": preview_field(args, "description"),
            },
            "reload": "interface configuration"
        })),
        "dns.host_override.create" => Ok(json!({
            "kind": "create",
            "resource": "Unbound host override",
            "fields": {
                "hostname": preview_field(args, "hostname"),
                "domain": preview_field(args, "domain"),
                "rr": str_arg(args, "rr").unwrap_or("A"),
                "server": preview_field(args, "server"),
                "mxprio": args.get("mxprio").cloned().unwrap_or(Value::Null),
                "mx": preview_field(args, "mx"),
                "txtdata": preview_field(args, "txtdata"),
                "ttl": args.get("ttl").cloned().unwrap_or(Value::Null),
                "description": preview_field(args, "description")
            },
            "reload": "Unbound reconfigure"
        })),
        "routing.static_route.create" => Ok(json!({
            "kind": "create",
            "resource": "static route",
            "fields": {
                "network": preview_field(args, "network"),
                "gateway": preview_field(args, "gateway"),
                "description": preview_field(args, "description"),
                "enabled": bool_arg(args, "enabled").unwrap_or(true)
            },
            "reload": "routes reconfigure"
        })),
        "firewall.port_forward.create" => Ok(json!({
            "kind": "create",
            "resource": "port forward (destination NAT)",
            "fields": {
                "description": preview_field(args, "description"),
                "interface": preview_field(args, "interface"),
                "protocol": str_arg(args, "protocol").unwrap_or("TCP"),
                "ip_protocol": str_arg(args, "ip_protocol").unwrap_or("inet"),
                "source_net": preview_field(args, "source_net"),
                "source_port": preview_field(args, "source_port"),
                "destination_net": preview_field(args, "destination_net"),
                "destination_port": preview_field(args, "destination_port"),
                "target": preview_field(args, "target"),
                "local_port": preview_field(args, "local_port"),
                "log": bool_arg(args, "log").unwrap_or(false)
            },
            "reload": "firewall filter"
        })),
        "dhcp.kea_reservation4.create" => Ok(json!({
            "kind": "create",
            "resource": "Kea DHCPv4 reservation",
            "fields": {
                "subnet_uuid": preview_field(args, "subnet_uuid"),
                "ip_address": preview_field(args, "ip_address"),
                "hw_address": preview_field(args, "hw_address"),
                "hostname": preview_field(args, "hostname"),
                "description": preview_field(args, "description")
            },
            "reload": "Kea DHCPv4 reconfigure"
        })),
        "mcp.call_tool" => Ok(json!({
            "kind": "execute",
            "resource": "external MCP tool call",
            "fields": {
                "server": preview_field(args, "server"),
                "tool": preview_field(args, "tool"),
                "description": preview_field(args, "description"),
                "arguments": redact_json_owned(args.get("arguments").cloned().unwrap_or_else(|| json!({})))
            },
            "reload": "MCP server tool execution (plan-gated, not an OPNsense reload)"
        })),
        other => Err(format!("unhandled write tool {other}")),
    }
}

/// Execute one approved write step. Secrets have already been substituted.
pub async fn execute_write(
    spec: &ToolSpec,
    args: &Value,
    api: &dyn OpnsenseApi,
) -> Result<Value, String> {
    validate_write(spec, args)?;
    match spec.name.as_str() {
        "firewall.rule.create" => {
            let mut rule = Map::new();
            rule.insert(
                "description".into(),
                json!(str_arg(args, "description").unwrap_or("")),
            );
            if let Some(v) = str_arg(args, "interface") {
                rule.insert("interface".into(), json!(v));
            }
            rule.insert(
                "action".into(),
                json!(str_arg(args, "action").unwrap_or("pass")),
            );
            rule.insert(
                "ipprotocol".into(),
                json!(str_arg(args, "ip_protocol").unwrap_or("inet")),
            );
            let protocol = str_arg(args, "protocol").unwrap_or("any");
            rule.insert(
                "protocol".into(),
                json!(if protocol.eq_ignore_ascii_case("any") {
                    "any".to_string()
                } else {
                    protocol.to_ascii_uppercase()
                }),
            );
            if let Some(v) = str_arg(args, "source_net") {
                rule.insert("source_net".into(), json!(v));
            }
            if let Some(v) = str_arg(args, "source_port") {
                if !v.is_empty() {
                    rule.insert("source_port".into(), json!(v));
                }
            }
            if let Some(v) = str_arg(args, "destination_net") {
                rule.insert("destination_net".into(), json!(v));
            }
            if let Some(v) = str_arg(args, "destination_port") {
                if !v.is_empty() {
                    rule.insert("destination_port".into(), json!(v));
                }
            }
            rule.insert("log".into(), json!(bool_arg(args, "log").unwrap_or(false)));

            let added = api
                .post("firewall/filter/addRule", &json!({ "rule": rule }))
                .await
                .map_err(|e| e.to_string())?;
            let applied = api
                .post("firewall/filter/apply", &json!({}))
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({ "add": added, "apply": applied, "applied": true }))
        }
        "firewall.rule.toggle" => {
            let uuid = require_uuid(args)?;
            let enabled = bool_arg(args, "enabled").unwrap_or(false);
            let result = api
                .post(
                    &format!("firewall/filter/toggleRule/{uuid}/{}", if enabled { 1 } else { 0 }),
                    &json!({}),
                )
                .await
                .map_err(|e| e.to_string())?;
            let applied = api
                .post("firewall/filter/apply", &json!({}))
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({"toggle": result, "apply": applied, "applied": true}))
        }
        "firewall.rule.delete" => {
            let uuid = require_uuid(args)?;
            let result = api
                .post(&format!("firewall/filter/delRule/{uuid}"), &json!({}))
                .await
                .map_err(|e| e.to_string())?;
            let applied = api
                .post("firewall/filter/apply", &json!({}))
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({"delete": result, "apply": applied, "applied": true}))
        }
        "firewall.filter.apply" => {
            let result = api
                .post("firewall/filter/apply", &json!({}))
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({"apply": result, "applied": true}))
        }
        "firewall.alias.create" => {
            let alias = json!({
                "name": str_arg(args, "name").unwrap_or(""),
                "type": str_arg(args, "type").unwrap_or("network"),
                "content": str_arg(args, "content").unwrap_or(""),
                "description": str_arg(args, "description").unwrap_or(""),
            });
            let added = api
                .post("firewall/alias/addItem", &json!({ "alias": alias }))
                .await
                .map_err(|e| e.to_string())?;
            let reconfigured = api
                .post("firewall/alias/reconfigure", &json!({}))
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({ "add": added, "reconfigure": reconfigured }))
        }
        "interfaces.vlan.create" => {
            let vlan = json!({
                "if": str_arg(args, "parent_interface").unwrap_or(""),
                "tag": args.get("tag").and_then(|v| v.as_i64()).unwrap_or(0),
                "descr": str_arg(args, "description").unwrap_or(""),
            });
            let added = api
                .post("interfaces/vlan_settings/addItem", &json!({ "vlan": vlan }))
                .await
                .map_err(|e| e.to_string())?;
            let reconfigured = api
                .post("interfaces/vlan_settings/reconfigure", &json!({}))
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({ "add": added, "reconfigure": reconfigured }))
        }
        "dns.host_override.create" => {
            let rr = str_arg(args, "rr").unwrap_or("A");
            let mut host = Map::new();
            host.insert("enabled".into(), json!("1"));
            host.insert("hostname".into(), json!(str_arg(args, "hostname").unwrap_or("")));
            host.insert("domain".into(), json!(str_arg(args, "domain").unwrap_or("")));
            host.insert("rr".into(), json!(rr));
            if let Some(server) = str_arg(args, "server").filter(|s| !s.is_empty()) {
                host.insert("server".into(), json!(server));
            }
            if let Some(mxprio) = args.get("mxprio").and_then(|v| v.as_i64()) {
                host.insert("mxprio".into(), json!(mxprio.to_string()));
            }
            if let Some(mx) = str_arg(args, "mx").filter(|s| !s.is_empty()) {
                host.insert("mx".into(), json!(mx));
            }
            if let Some(txt) = str_arg(args, "txtdata").filter(|s| !s.is_empty()) {
                host.insert("txtdata".into(), json!(txt));
            }
            if let Some(ttl) = args.get("ttl").and_then(|v| v.as_i64()) {
                host.insert("ttl".into(), json!(ttl.to_string()));
            }
            if let Some(desc) = str_arg(args, "description").filter(|s| !s.is_empty()) {
                host.insert("description".into(), json!(desc));
            }
            let added = api
                .post(
                    "unbound/settings/addHostOverride",
                    &json!({ "host": Value::Object(host) }),
                )
                .await
                .map_err(|e| e.to_string())?;
            let reconfigured = api
                .post("unbound/service/reconfigure", &json!({}))
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({ "add": added, "reconfigure": reconfigured }))
        }
        "routing.static_route.create" => {
            let enabled = bool_arg(args, "enabled").unwrap_or(true);
            let route = json!({
                "network": str_arg(args, "network").unwrap_or(""),
                "gateway": str_arg(args, "gateway").unwrap_or(""),
                "descr": str_arg(args, "description").unwrap_or(""),
                "enabled": if enabled { "1" } else { "0" }
            });
            let added = api
                .post("routes/routes/addroute", &json!({ "route": route }))
                .await
                .map_err(|e| e.to_string())?;
            let reconfigured = api
                .post("routes/routes/reconfigure", &json!({}))
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({ "add": added, "reconfigure": reconfigured }))
        }
        "firewall.port_forward.create" => {
            let protocol = str_arg(args, "protocol").unwrap_or("TCP").to_ascii_lowercase();
            let dest_net = str_arg(args, "destination_net")
                .filter(|s| !s.is_empty())
                .unwrap_or("wanip");
            let dest_port = str_arg(args, "destination_port").unwrap_or("");
            let source_net = str_arg(args, "source_net")
                .filter(|s| !s.is_empty())
                .unwrap_or("any");
            let mut source = Map::new();
            source.insert("network".into(), json!(source_net));
            if let Some(sp) = str_arg(args, "source_port").filter(|s| !s.is_empty()) {
                source.insert("port".into(), json!(sp));
            }
            let mut destination = Map::new();
            destination.insert("network".into(), json!(dest_net));
            destination.insert("port".into(), json!(dest_port));
            let local_port = str_arg(args, "local_port")
                .filter(|s| !s.is_empty())
                .unwrap_or(dest_port);
            let rule = json!({
                "interface": str_arg(args, "interface").unwrap_or(""),
                "ipprotocol": str_arg(args, "ip_protocol").unwrap_or("inet"),
                "protocol": protocol,
                "source": Value::Object(source),
                "destination": Value::Object(destination),
                "target": str_arg(args, "target").unwrap_or(""),
                "local-port": local_port,
                "descr": str_arg(args, "description").unwrap_or(""),
                "log": if bool_arg(args, "log").unwrap_or(false) { "1" } else { "0" },
                "disabled": "0"
            });
            let added = api
                .post("firewall/d_nat/addRule", &json!({ "rule": rule }))
                .await
                .map_err(|e| e.to_string())?;
            let applied = api
                .post("firewall/d_nat/apply", &json!({}))
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({ "add": added, "apply": applied, "applied": true }))
        }
        "dhcp.kea_reservation4.create" => {
            let mut reservation = Map::new();
            reservation.insert(
                "subnet".into(),
                json!(str_arg(args, "subnet_uuid").unwrap_or("")),
            );
            reservation.insert(
                "ip_address".into(),
                json!(str_arg(args, "ip_address").unwrap_or("")),
            );
            reservation.insert(
                "hw_address".into(),
                json!(str_arg(args, "hw_address").unwrap_or("")),
            );
            if let Some(hostname) = str_arg(args, "hostname").filter(|s| !s.is_empty()) {
                reservation.insert("hostname".into(), json!(hostname));
            }
            if let Some(desc) = str_arg(args, "description").filter(|s| !s.is_empty()) {
                reservation.insert("description".into(), json!(desc));
            }
            let added = api
                .post(
                    "kea/dhcpv4/addReservation",
                    &json!({ "reservation": Value::Object(reservation) }),
                )
                .await
                .map_err(|e| e.to_string())?;
            let reconfigured = api
                .post("kea/service/reconfigure", &json!({}))
                .await
                .map_err(|e| e.to_string())?;
            Ok(json!({ "add": added, "reconfigure": reconfigured }))
        }
        other => Err(format!("unhandled write tool {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::RiskTier;
    use crate::tools::ToolRegistry;

    fn write_spec(name: &str) -> ToolSpec {
        ToolRegistry::builtin().get(name).unwrap().clone()
    }

    #[test]
    fn validates_rule_create() {
        let spec = write_spec("firewall.rule.create");
        let ok = json!({
            "description": "Allow guest internet",
            "interface": "opt1",
            "source_net": "192.168.30.0/24",
            "destination_net": "any"
        });
        assert!(validate_write(&spec, &ok).is_ok());
        let bad_proto = json!({
            "description": "x",
            "interface": "lan",
            "source_net": "any",
            "destination_net": "any",
            "protocol": "SCTP-typo"
        });
        assert!(validate_write(&spec, &bad_proto).is_err());
        let missing = json!({"description": "x", "interface": "lan"});
        assert!(validate_write(&spec, &missing).is_err());
    }

    #[test]
    fn validates_alias_and_vlan() {
        let alias = write_spec("firewall.alias.create");
        assert!(validate_write(&alias, &json!({"name": "guest_net", "content": "192.168.30.0/24"})).is_ok());
        assert!(validate_write(&alias, &json!({"name": "bad name!", "content": "x"})).is_err());

        let vlan = write_spec("interfaces.vlan.create");
        assert!(validate_write(&vlan, &json!({"parent_interface": "igc1", "tag": 30})).is_ok());
        assert!(validate_write(&vlan, &json!({"parent_interface": "igc1", "tag": 4095})).is_err());
        assert!(validate_write(&vlan, &json!({"parent_interface": "igc1", "tag": 0})).is_err());
    }

    #[test]
    fn step_titles_are_human_readable() {
        let spec = write_spec("interfaces.vlan.create");
        let title = default_step_title(&spec, &json!({"parent_interface": "igc1", "tag": 30}));
        assert_eq!(title, "Create VLAN 30 on igc1");
    }

    #[test]
    fn risk_is_write_only() {
        let spec = write_spec("firewall.rule.create");
        assert_eq!(spec.kind, ToolKind::Write);
        assert_eq!(spec.risk, RiskTier::PlanWrite);
        assert!(spec.requires_approval());
    }
}
