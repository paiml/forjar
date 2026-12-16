//! FJ-CODEBUILD-001 row 7: the buildspec file of a `codebuild_project`.
//!
//! Flattened into `CloudSpec`, so the YAML key stays top level. The field is
//! skip-when-unset, so no existing resource's hash or serialised form moves.
//! The bytes of the file it names are folded into `hash_desired_state`
//! (`planner/hashing.rs`) only when the field is set.

/// The CodeBuild declaration fields that apply to every resource type.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CodeBuildSpec {
    /// Path to the buildspec file. A literal: `{{` is refused at parse, so the
    /// planner reads exactly the path written. Its bytes are part of the hash.
    #[serde(
        rename = "cb_buildspec",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub cb_buildspec: Option<String>,
}
