//! Reusable skills/playbooks: built-in operator procedures plus custom
//! operator-defined instruction packs, loaded on demand via `skill.load`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::store::Store;

pub const SETTINGS_KEY: &str = "custom_skills";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillView {
    pub name: String,
    pub description: String,
    pub body: String,
    pub builtin: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct CustomSkillInput {
    pub name: String,
    pub description: String,
    pub body: String,
}

struct Builtin {
    name: &'static str,
    description: &'static str,
    body: &'static str,
}

const BUILTINS: &[Builtin] = &[
    Builtin {
        name: "guest-vlan-wifi",
        description: "Plan an isolated guest VLAN/WiFi with DHCP and internet-only firewall rules",
        body: "Guest network workflow:\n1. Read interfaces.overview, interfaces.vlans.list, interfaces.assignment.list, firewall.aliases.list, firewall.rules.list, dhcp.kea_subnets4.list and subnet/routing info. Confirm the parent interface device, existing VLAN tags, non-overlapping guest subnet, gateway address, DNS resolver, and whether WiFi is on OPNsense or an external AP controller.\n2. Pick the smallest safe scope: VLAN device (interfaces.vlan.create), interface assignment if available (otherwise flag the manual GUI step), DHCP subnet/pool/reservation (Kea APIs), optional firewall alias (firewall.alias.create), and firewall rules on the guest interface: allow guest -> DNS/firewall and internet, block guest -> LAN/management/other internal subnets, stateful. Prefer narrow destination/source rules.\n3. Check the management/anti-lockout path before any rule that could block the operator; never change WAN or management rules for a guest network.\n4. Apply filter changes via firewall.filter.apply as the LAST step; validate duplicate aliases/VLAN tags; keep the plan small enough to review.\n5. For external APs (UniFi/Omada) without controller tools, list exact SSID/VLAN/tag/DHCP mapping and mark AP configuration as a manual step. Warn about connectivity-sensitive rules and explain auto-revert/Keep changes.",
    },
    Builtin {
        name: "firewall-review",
        description: "Audit existing firewall rules for risky, broad, duplicate or stale entries",
        body: "Firewall review workflow:\n1. Read firewall.rules.list, firewall.aliases.list, interfaces.overview, interfaces.assignment.list and services.list. Use system.inventory to learn installed firewall-related plugins.\n2. Group rules by interface and direction; flag: any-any pass rules, disabled-but-broad rules, rules on WAN allowing inbound management, rules bypassing VLAN isolation, orphaned aliases, missing descriptions, duplicate rules, and logging gaps.\n3. Produce a findings table artifact (severity, interface, action, source, destination, port, why it matters, suggested narrow fix). Do not claim a rule is active or risky without checking enabled/interface/action fields.\n4. Offer a plan only for clearly beneficial narrow changes; removing/toggling rules or applying filters is high-risk and requires typed confirmation + auto-revert. Preserve the operator's management path.",
    },
    Builtin {
        name: "port-forward",
        description: "Plan a destination NAT port forward safely",
        body: "Port-forward workflow:\n1. Read firewall.port_forwards.list, firewall.rules.list, firewall.aliases.list, interfaces.overview, dhcp.kea_reservations4.list (or ISC leases) to identify the WAN interface, internal target host, existing duplicate forwards and aliases.\n2. Confirm service protocol (TCP/UDP), external destination/port, internal target IP or alias, internal port if different, source restriction if possible, and whether the target has a static reservation.\n3. Propose firewall.port_forward.create with a unique description; optionally recommend a scoped source restriction. Applying D_NAT reloads the filter and is connectivity-sensitive; warn that it is high-risk and auto-reverted unless kept.\n4. Verify with firewall.port_forwards.list after approval if the operator asks; never invent an external exposure or target IP.",
    },
    Builtin {
        name: "dns-override",
        description: "Plan a safe Unbound host override",
        body: "DNS override workflow:\n1. Read dns.host_overrides.list, services.list and interfaces.overview; confirm Unbound is running and whether a legacy/dnsmasq resolver is in use. Avoid duplicate hostname+domain entries and wildcard records unless explicitly requested.\n2. Confirm RR type (A/AAAA/MX/TXT), host, domain, target server/MX/TXT value, optional TTL and description. Wildcard overrides are high-risk (can break LAN resolution).\n3. Propose dns.host_override.create; it reconfigures Unbound. Warn that resolver changes can interrupt DNS briefly and are auto-reverted for wildcard/high-risk cases.\n4. Verify with dns.host_overrides.list or diagnostics.dns_reverse_lookup after approval when useful.",
    },
    Builtin {
        name: "wireguard-audit",
        description: "Inspect WireGuard peers without exposing private keys/PSKs",
        body: "WireGuard inspection workflow:\n1. Read wireguard.servers.list and wireguard.clients.list. Private keys and PSKs are redacted; never ask the operator to paste them into chat.\n2. Check enabled state, tunnel addresses/AllowedIPs for overlaps, peer endpoints/ports, keepalive, and whether routes/firewall rules allow UDP port traffic. Use services.list and diagnostics.route_table for context.\n3. Summarize peers in a table/metrics artifact and flag overlaps, disabled peers, broad AllowedIPs (0.0.0.0/0) or missing descriptions.\n4. Key generation/peer creation is not implemented by a typed tool in this build; explain the manual OPNsense path and do not invent keys or endpoints.",
    },
    Builtin {
        name: "change-safety",
        description: "Router self-preservation checklist before any connectivity-sensitive plan",
        body: "Change safety checklist (you run on this router):\n1. Read current management path: interfaces.overview, firewall.rules.list (anti-lockout/management rules), interfaces.assignment.list, routing.gateway_status, dns/services state.\n2. Identify every step that can cut the operator's WebGUI/SSH, LAN, DNS or WAN: WAN/interface changes, firewall filter apply, rule toggle/delete, broad/block rules, NAT/port forwards, static routes, wildcard DNS. These are high-risk plans requiring typed hostname confirmation and auto-revert.\n3. Prefer additive, narrow pass rules; never block/delete/disable the interface/subnet/port used for management without explicit warning; avoid state flushes/reboots.\n4. Tell the operator which step may interrupt connectivity, how to Keep changes before the timer, and what auto-revert restores. Verify with a read after approval when possible.",
    },
];

fn custom_key(name: &str) -> String {
    name.to_ascii_lowercase()
}

fn validate_custom(name: &str, description: &str, body: &str) -> Result<String, String> {
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'))
        || !name.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
    {
        return Err("skill name must be 1-64 lowercase letters/digits/underscore/hyphen".into());
    }
    if description.trim().is_empty() || description.chars().count() > 240 {
        return Err("skill description is required (max 240 chars)".into());
    }
    if body.trim().is_empty() || body.chars().count() > 8000 {
        return Err("skill body is required (max 8000 chars)".into());
    }
    if BUILTINS.iter().any(|b| b.name == name) {
        return Err("skill name conflicts with a built-in skill".into());
    }
    Ok(name)
}

pub async fn load_custom(store: &Store) -> AppResult<Vec<SkillView>> {
    let value = store
        .get_setting(SETTINGS_KEY)
        .await?
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let list: Vec<SkillView> = serde_json::from_value(value).unwrap_or_default();
    Ok(list.into_iter().filter(|s| !s.builtin).collect())
}

async fn save_custom(store: &Store, custom: &[SkillView]) -> AppResult<()> {
    store
        .set_setting(SETTINGS_KEY, &serde_json::to_value(custom)?)
        .await
}

pub async fn list(store: &Store) -> AppResult<Vec<SkillView>> {
    let mut out: Vec<SkillView> = BUILTINS
        .iter()
        .map(|b| SkillView {
            name: b.name.to_string(),
            description: b.description.to_string(),
            body: b.body.to_string(),
            builtin: true,
            enabled: true,
        })
        .collect();
    for mut skill in load_custom(store).await? {
        skill.builtin = false;
        out.push(skill);
    }
    out.sort_by(|a, b| b.builtin.cmp(&a.builtin).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}

pub async fn index(store: &Store) -> AppResult<Vec<(String, String)>> {
    Ok(list(store)
        .await?
        .into_iter()
        .filter(|s| s.enabled)
        .map(|s| (s.name, s.description))
        .collect())
}

pub async fn get(store: &Store, name: &str) -> AppResult<Option<SkillView>> {
    let key = name.trim().to_ascii_lowercase();
    Ok(list(store).await?.into_iter().find(|s| s.name == key))
}

pub async fn save(store: &Store, input: CustomSkillInput) -> AppResult<SkillView> {
    let name = validate_custom(&input.name, &input.description, &input.body)
        .map_err(AppError::bad_request)?;
    let mut custom = load_custom(store).await?;
    if let Some(existing) = custom.iter_mut().find(|s| s.name == name) {
        existing.description = input.description.trim().to_string();
        existing.body = input.body.trim().to_string();
        existing.enabled = true;
        existing.builtin = false;
        let updated = existing.clone();
        save_custom(store, &custom).await?;
        return Ok(updated);
    }
    if custom.len() >= 50 {
        return Err(AppError::bad_request("at most 50 custom skills are supported"));
    }
    let skill = SkillView {
        name: name.clone(),
        description: input.description.trim().to_string(),
        body: input.body.trim().to_string(),
        builtin: false,
        enabled: true,
    };
    custom.push(skill.clone());
    save_custom(store, &custom).await?;
    Ok(skill)
}

pub async fn delete(store: &Store, name: &str) -> AppResult<()> {
    let key = custom_key(name.trim());
    if BUILTINS.iter().any(|b| b.name == key) {
        return Err(AppError::bad_request("built-in skills cannot be deleted"));
    }
    let mut custom = load_custom(store).await?;
    let before = custom.len();
    custom.retain(|s| s.name != key);
    if custom.len() == before {
        return Err(AppError::NotFound);
    }
    save_custom(store, &custom).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn builtins_and_custom_skills_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("skills.db")).await.unwrap();
        let builtins = list(&store).await.unwrap();
        assert!(builtins.iter().any(|s| s.name == "guest-vlan-wifi" && s.builtin));
        assert!(get(&store, "change-safety").await.unwrap().is_some());

        let saved = save(
            &store,
            CustomSkillInput {
                name: " House-Rules ".into(),
                description: "Site-specific naming rules".into(),
                body: "VLAN 10 = management; guest VLANs start at 30.".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.name, "house-rules");
        assert!(!saved.builtin);
        let loaded = get(&store, "House-Rules").await.unwrap().unwrap();
        assert_eq!(loaded.body, "VLAN 10 = management; guest VLANs start at 30.");
        let index = index(&store).await.unwrap();
        assert!(index.iter().any(|(n, _)| n == "house-rules"));

        assert!(save(&store, CustomSkillInput {
            name: "House-Rules".into(),
            description: "Updated".into(),
            body: "Updated body".into(),
        }).await.is_ok());
        assert!(save(&store, CustomSkillInput {
            name: "../bad".into(),
            description: "x".into(),
            body: "y".into(),
        }).await.is_err());
        assert!(save(&store, CustomSkillInput {
            name: "guest-vlan-wifi".into(),
            description: "x".into(),
            body: "y".into(),
        }).await.is_err());
        delete(&store, "house-rules").await.unwrap();
        assert!(get(&store, "house-rules").await.unwrap().is_none());
        assert!(delete(&store, "change-safety").await.is_err());
    }
}
