use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskTier {
    /// Read-only query or artifact generation. Runs without approval.
    Read,
    /// Normal configuration change. Captured into a plan and approved by a user.
    PlanWrite,
    /// Connectivity-affecting or destructive change. Typed confirmation + auto-revert.
    HighRisk,
    /// Never exposed as a tool.
    Forbidden,
}

impl RiskTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::PlanWrite => "plan_write",
            Self::HighRisk => "high_risk",
            Self::Forbidden => "forbidden",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "read" => Some(Self::Read),
            "plan_write" => Some(Self::PlanWrite),
            "high_risk" => Some(Self::HighRisk),
            "forbidden" => Some(Self::Forbidden),
            _ => None,
        }
    }

    pub fn requires_approval(self) -> bool {
        matches!(self, Self::PlanWrite | Self::HighRisk)
    }

    pub fn requires_typed_confirmation(self) -> bool {
        matches!(self, Self::HighRisk)
    }

    pub fn requires_auto_revert(self) -> bool {
        matches!(self, Self::HighRisk)
    }
}

/// Raise the risk of connectivity-sensitive write steps automatically. Router
/// self-preservation is not optional: changes that can cut the operator's
/// management path, DNS or WAN get typed confirmation and auto-revert even
/// though the registry defaults them to ordinary plan writes.
pub fn assess_write_risk(tool_name: &str, args: &Value, floor: RiskTier) -> RiskTier {
    let arg_str = |key: &str| args.get(key).and_then(|v| v.as_str()).unwrap_or("");
    let mut implied = RiskTier::PlanWrite;
    match tool_name {
        // Applying filter changes, changing/deleting rules, or altering routing
        // or NAT can cut access to the firewall or the internet.
        "firewall.filter.apply"
        | "firewall.rule.toggle"
        | "firewall.rule.delete"
        | "firewall.port_forward.create"
        | "routing.static_route.create" => implied = RiskTier::HighRisk,
        "firewall.rule.create" => {
            let action = arg_str("action");
            let action = if action.is_empty() { "pass" } else { action };
            let iface = arg_str("interface");
            let broad = arg_str("source_net") == "any" && arg_str("destination_net") == "any";
            if action != "pass"
                || iface.eq_ignore_ascii_case("wan")
                || iface.eq_ignore_ascii_case("any")
                || broad
            {
                implied = RiskTier::HighRisk;
            }
        }
        "dns.host_override.create" => {
            // Wildcard DNS mistakes can break Internet resolution for the whole LAN.
            if arg_str("hostname") == "*" {
                implied = RiskTier::HighRisk;
            }
        }
        _ => {}
    }
    std::cmp::max(floor, implied)
}

/// Plan risk is the highest risk among its steps. An empty plan is never
/// executable and is classified as high risk defensively.
pub fn plan_risk(steps: impl IntoIterator<Item = RiskTier>) -> RiskTier {
    let mut max = RiskTier::Read;
    for tier in steps {
        if tier > max {
            max = tier;
        }
    }
    if max == RiskTier::Read {
        RiskTier::HighRisk
    } else {
        max
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn risk_ordering_and_flags() {
        assert!(RiskTier::HighRisk > RiskTier::PlanWrite);
        assert!(RiskTier::PlanWrite > RiskTier::Read);
        assert!(!RiskTier::Read.requires_approval());
        assert!(RiskTier::PlanWrite.requires_approval());
        assert!(RiskTier::HighRisk.requires_typed_confirmation());
        assert!(RiskTier::HighRisk.requires_auto_revert());
        assert!(!RiskTier::PlanWrite.requires_auto_revert());
    }

    #[test]
    fn plan_risk_takes_maximum() {
        assert_eq!(
            plan_risk([RiskTier::Read, RiskTier::PlanWrite, RiskTier::Read]),
            RiskTier::PlanWrite
        );
        assert_eq!(
            plan_risk([RiskTier::PlanWrite, RiskTier::HighRisk]),
            RiskTier::HighRisk
        );
        assert_eq!(plan_risk([]), RiskTier::HighRisk);
    }

    #[test]
    fn serde_roundtrip() {
        let json = serde_json::to_string(&RiskTier::PlanWrite).unwrap();
        assert_eq!(json, "\"plan_write\"");
        let parsed: RiskTier = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, RiskTier::PlanWrite);
    }

    #[test]
    fn connectivity_sensitive_writes_escalate_to_high_risk() {
        use serde_json::json;
        assert_eq!(
            assess_write_risk("firewall.filter.apply", &json!({}), RiskTier::PlanWrite),
            RiskTier::HighRisk
        );
        assert_eq!(
            assess_write_risk(
                "firewall.rule.create",
                &json!({"description":"block","interface":"lan","source_net":"any","destination_net":"any","action":"block"}),
                RiskTier::PlanWrite
            ),
            RiskTier::HighRisk
        );
        assert_eq!(
            assess_write_risk(
                "firewall.rule.create",
                &json!({"description":"allow guest","interface":"opt1","source_net":"192.168.30.0/24","destination_net":"any"}),
                RiskTier::PlanWrite
            ),
            RiskTier::PlanWrite
        );
        assert_eq!(
            assess_write_risk("routing.static_route.create", &json!({}), RiskTier::PlanWrite),
            RiskTier::HighRisk
        );
        assert_eq!(
            assess_write_risk("firewall.port_forward.create", &json!({}), RiskTier::PlanWrite),
            RiskTier::HighRisk
        );
        assert_eq!(
            assess_write_risk("dns.host_override.create", &json!({"hostname":"*"}), RiskTier::PlanWrite),
            RiskTier::HighRisk
        );
        assert_eq!(
            assess_write_risk("firewall.alias.create", &json!({}), RiskTier::PlanWrite),
            RiskTier::PlanWrite
        );
    }
}
