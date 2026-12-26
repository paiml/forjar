//! FJ-CODEBUILD-001 §4.3: read-only apply script helper for guarded and unguarded types.

use super::dispatch_guarded::{apply_script_mode, guarded_apply, is_guarded, ApplyMode};
use crate::core::error::ForjarError;
use crate::core::resolver::{has_unresolved_secret, with_secret_placeholders};
use crate::core::types::Resource;
use indexmap::IndexMap;
use std::borrow::Cow;

/// Per-mode result returned by [`apply_scripts_for_read`].
#[derive(Debug)]
pub enum ReadScript {
    /// Script generated for this mode.
    Script(String),
    /// Mode has no script to inspect (unguarded `Update`, pending generator, or observe-only).
    Skipped,
    /// Script generation failed with a real error.
    Failed(ForjarError),
}

impl ReadScript {
    /// Return the generated script text, or `None` when skipped or failed.
    pub fn into_script(self) -> Option<String> {
        match self {
            Self::Script(s) => Some(s),
            Self::Skipped | Self::Failed(_) => None,
        }
    }
}

/// Whether [`apply_scripts_for_read`] substitutes secret placeholders before codegen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadMask {
    /// Substitute `{{secrets.*}}` placeholders (for `lint` and `quality_gate`).
    Masked,
    /// Generate from the resource verbatim (refuses unresolved secrets).
    Plain,
}

fn maybe_mask(resource: &Resource, mask: ReadMask) -> Result<Cow<'_, Resource>, ForjarError> {
    if mask == ReadMask::Plain || !has_unresolved_secret(resource) {
        return Ok(Cow::Borrowed(resource));
    }
    with_secret_placeholders(resource)
        .map(Cow::Owned)
        .ok_or_else(|| {
            ForjarError::other("resource carries a secret reference that could not be masked")
        })
}

fn to_read(res: Result<String, ForjarError>) -> ReadScript {
    match res {
        Ok(s) => ReadScript::Script(s),
        Err(e) => ReadScript::Failed(e),
    }
}

/// Produce per-mode read-only apply scripts for `Create` and `Update` (FJ-CODEBUILD-001 §4.3).
pub fn apply_scripts_for_read(
    resource: &Resource,
    _resources: &IndexMap<String, Resource>,
    mask: ReadMask,
) -> [(ApplyMode, ReadScript); 2] {
    if is_guarded(&resource.resource_type) {
        let for_mode = |mode| {
            if guarded_apply(&resource.resource_type, mode).is_none() {
                ReadScript::Skipped
            } else {
                to_read(maybe_mask(resource, mask).and_then(|r| apply_script_mode(&r, mode)))
            }
        };
        return [
            (ApplyMode::Create, for_mode(ApplyMode::Create)),
            (ApplyMode::Update, for_mode(ApplyMode::Update)),
        ];
    }
    let create = to_read(
        maybe_mask(resource, mask).and_then(|r| apply_script_mode(&r, ApplyMode::Unguarded)),
    );
    [
        (ApplyMode::Create, create),
        (ApplyMode::Update, ReadScript::Skipped),
    ]
}
