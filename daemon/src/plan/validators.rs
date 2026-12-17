use std::collections::HashSet;

use crate::plan::DraftStep;

/// Cross-step consistency checks that must hold before a plan can be shown for
/// approval. LLM commentary is advisory; these checks are authoritative.
pub fn validate_drafts(steps: &[DraftStep]) -> Result<(), String> {
    if steps.is_empty() {
        return Err("plan has no steps".into());
    }
    if steps.len() > 32 {
        return Err("plan has too many steps (limit 32)".into());
    }

    let mut alias_names: HashSet<String> = HashSet::new();
    let mut vlan_tags: HashSet<i64> = HashSet::new();
    let mut delete_rule_uuids: HashSet<String> = HashSet::new();
    let mut host_overrides: HashSet<String> = HashSet::new();
    let mut route_networks: HashSet<String> = HashSet::new();
    let mut forward_keys: HashSet<String> = HashSet::new();
    let mut kea_reservations: HashSet<(String, String)> = HashSet::new();
    let mut first_firewall_write: Option<usize> = None;
    let mut apply_index: Option<usize> = None;

    for (idx, step) in steps.iter().enumerate() {
        match step.tool_name.as_str() {
            "firewall.alias.create" => {
                if let Some(name) = step.args.get("name").and_then(|v| v.as_str()) {
                    if !alias_names.insert(name.to_ascii_lowercase()) {
                        return Err(format!("duplicate alias name '{name}' in plan"));
                    }
                    if vlan_tags.contains(&0) {
                        // unreachable; keeps branches simple
                    }
                }
            }
            "interfaces.vlan.create" => {
                if let Some(tag) = step.args.get("tag").and_then(|v| v.as_i64()) {
                    if !vlan_tags.insert(tag) {
                        return Err(format!("duplicate VLAN tag {tag} in plan"));
                    }
                }
            }
            "firewall.rule.delete" => {
                if let Some(uuid) = step.args.get("uuid").and_then(|v| v.as_str()) {
                    if !delete_rule_uuids.insert(uuid.to_string()) {
                        return Err(format!("rule {uuid} is deleted more than once"));
                    }
                }
            }
            "firewall.filter.apply" => {
                if apply_index.is_some() {
                    return Err("firewall.filter.apply appears more than once".into());
                }
                apply_index = Some(idx);
            }
            "dns.host_override.create" => {
                let host = step.args.get("hostname").and_then(|v| v.as_str()).unwrap_or("");
                let domain = step.args.get("domain").and_then(|v| v.as_str()).unwrap_or("");
                if !host.is_empty() && !domain.is_empty() {
                    let key = format!("{}.{}", host.to_ascii_lowercase(), domain.to_ascii_lowercase());
                    if !host_overrides.insert(key.clone()) {
                        return Err(format!("duplicate DNS host override '{key}' in plan"));
                    }
                }
            }
            "routing.static_route.create" => {
                if let Some(network) = step.args.get("network").and_then(|v| v.as_str()) {
                    if !route_networks.insert(network.to_ascii_lowercase()) {
                        return Err(format!("duplicate static route '{network}' in plan"));
                    }
                }
            }
            "firewall.port_forward.create" => {
                if let Some(descr) = step.args.get("description").and_then(|v| v.as_str()) {
                    if !forward_keys.insert(descr.to_ascii_lowercase()) {
                        return Err(format!("duplicate port-forward description '{descr}' in plan"));
                    }
                }
            }
            "dhcp.kea_reservation4.create" => {
                let subnet = step.args.get("subnet_uuid").and_then(|v| v.as_str()).unwrap_or("");
                let ip = step.args.get("ip_address").and_then(|v| v.as_str()).unwrap_or("");
                if !subnet.is_empty() && !ip.is_empty() && !kea_reservations.insert((subnet.to_string(), ip.to_string())) {
                    return Err(format!("duplicate Kea reservation for {ip} in plan"));
                }
            }
            name if name.starts_with("firewall.rule.") => {
                if first_firewall_write.is_none() {
                    first_firewall_write = Some(idx);
                }
            }
            _ => {}
        }
    }

    if let (Some(apply), Some(write)) = (apply_index, first_firewall_write) {
        if apply < write {
            return Err(
                "firewall.filter.apply must come after firewall rule changes".into(),
            );
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::RiskTier;
    use serde_json::json;

    fn step(name: &str, args: serde_json::Value) -> DraftStep {
        DraftStep::new(name, name, args, json!({}), RiskTier::PlanWrite)
    }

    #[test]
    fn rejects_empty_and_duplicate_resources() {
        assert!(validate_drafts(&[]).is_err());
        let dup_alias = vec![
            step("firewall.alias.create", json!({"name": "guest", "content": "x"})),
            step("firewall.alias.create", json!({"name": "Guest", "content": "y"})),
        ];
        assert!(validate_drafts(&dup_alias).unwrap_err().contains("duplicate alias"));
        let dup_vlan = vec![
            step("interfaces.vlan.create", json!({"parent_interface": "igc1", "tag": 30})),
            step("interfaces.vlan.create", json!({"parent_interface": "igc2", "tag": 30})),
        ];
        assert!(validate_drafts(&dup_vlan).unwrap_err().contains("duplicate VLAN"));
    }

    #[test]
    fn apply_must_follow_rule_writes() {
        let bad = vec![
            step("firewall.filter.apply", json!({})),
            step("firewall.rule.create", json!({"description": "x"})),
        ];
        assert!(validate_drafts(&bad).is_err());
        let good = vec![
            step("firewall.rule.create", json!({"description": "x"})),
            step("firewall.filter.apply", json!({})),
        ];
        assert!(validate_drafts(&good).is_ok());
    }

    #[test]
    fn rejects_duplicate_rule_delete() {
        let steps = vec![
            step("firewall.rule.delete", json!({"uuid": "abc"})),
            step("firewall.rule.delete", json!({"uuid": "abc"})),
        ];
        assert!(validate_drafts(&steps).is_err());
    }

    #[test]
    fn rejects_duplicate_new_resource_writes() {
        let hosts = vec![
            step("dns.host_override.create", json!({"hostname": "nas", "domain": "home.lan", "rr": "A"})),
            step("dns.host_override.create", json!({"hostname": "NAS", "domain": "home.lan", "rr": "A"})),
        ];
        assert!(validate_drafts(&hosts).unwrap_err().contains("duplicate DNS"));
        let routes = vec![
            step("routing.static_route.create", json!({"network": "10.20.0.0/16", "gateway": "WAN"})),
            step("routing.static_route.create", json!({"network": "10.20.0.0/16", "gateway": "WAN2"})),
        ];
        assert!(validate_drafts(&routes).unwrap_err().contains("duplicate static route"));
        let forwards = vec![
            step("firewall.port_forward.create", json!({"description": "HTTPS", "interface": "wan", "destination_port": "443", "target": "192.168.1.10"})),
            step("firewall.port_forward.create", json!({"description": "https", "interface": "wan", "destination_port": "8443", "target": "192.168.1.11"})),
        ];
        assert!(validate_drafts(&forwards).unwrap_err().contains("duplicate port-forward"));
        let kea = vec![
            step("dhcp.kea_reservation4.create", json!({"subnet_uuid": "s1", "ip_address": "192.168.30.10", "hw_address": "aa:bb:cc:dd:ee:01"})),
            step("dhcp.kea_reservation4.create", json!({"subnet_uuid": "s1", "ip_address": "192.168.30.10", "hw_address": "aa:bb:cc:dd:ee:02"})),
        ];
        assert!(validate_drafts(&kea).unwrap_err().contains("duplicate Kea reservation"));
    }
}
