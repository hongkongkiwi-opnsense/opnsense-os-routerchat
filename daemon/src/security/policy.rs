use serde::{Deserialize, Serialize};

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
}
