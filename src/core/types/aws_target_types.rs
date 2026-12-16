//! FJ-CODEBUILD-001 row 1: the AWS target of an AWS-control resource, and its
//! adoption flag. Flattened into `CloudSpec`, so the YAML keys stay top level.
//!
//! `aws_account` and `aws_region` are skip-when-unset, so no existing
//! resource's hash or serialised form moves. `adopt_overwrite` always
//! serialises (a plain `bool`), and it is on the hash denylist.

/// The account and region a resource is bound to, plus the one-time overwrite flag.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AwsTarget {
    /// 12-digit AWS account id, a literal. It names an account, so it is
    /// structural and is never template-resolved.
    #[serde(
        rename = "aws_account",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub aws_account: Option<String>,
    /// AWS region. Template-resolved like the other string fields.
    #[serde(
        rename = "aws_region",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub aws_region: Option<String>,
    /// Declared one-time overwrite of unrecorded managed fields, for a check
    /// that exits 1 only. Always serialised, as `false` when unset.
    #[serde(rename = "adopt_overwrite", default)]
    pub adopt_overwrite: bool,
}
