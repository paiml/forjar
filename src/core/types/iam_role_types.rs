//! W05a: `iam_role` declaration fields. Flattened into `Resource`; unset fields skip
//! serialising, so no existing resource's hash moves.

use std::collections::BTreeMap;

/// One statement: `effect` (Allow|Deny), `actions` (`service:Action`), `resources` (ARNs).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct IamStatement {
    pub effect: String,
    pub actions: Vec<String>,
    pub resources: Vec<String>,
}

/// A named inline policy.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct IamInlinePolicy {
    pub name: String,
    pub statements: Vec<IamStatement>,
}

/// Declaration fields for an `iam_role` resource.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct IamSpec {
    /// Role name.
    #[serde(rename = "iam_role", default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// IAM path (`/` or `/segment/`).
    #[serde(rename = "iam_path", default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Printable ASCII description.
    #[serde(
        rename = "iam_description",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<String>,
    /// Service principals, e.g. `lambda.amazonaws.com`.
    #[serde(rename = "iam_trust", default, skip_serializing_if = "Vec::is_empty")]
    pub trust: Vec<String>,
    /// Inline policies.
    #[serde(
        rename = "iam_inline_policies",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub inline_policies: Vec<IamInlinePolicy>,
    /// Managed policy ARNs.
    #[serde(
        rename = "iam_managed_policy_arns",
        default,
        skip_serializing_if = "Vec::is_empty"
    )]
    pub managed_policy_arns: Vec<String>,
    /// Session length in seconds (3600..=43200).
    #[serde(
        rename = "iam_max_session_duration",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub max_session_duration: Option<u32>,
    /// Tags, ordered for a stable canonical form.
    #[serde(
        rename = "iam_tags",
        default,
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub tags: BTreeMap<String, String>,
}
