//! FJ-SERVERLESS-001 W19: revision pointer ledger, post-apply observed graph
//! re-check, and rollback (spec §7 & §10.1 W19).

use super::{ApplyOutcome, NeutralResource, Provider, ProviderError};
use crate::core::error::ForjarError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// One immutable applied revision recorded in a [`RevisionLedger`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevisionRecord {
    pub revision_id: u64,
    pub resource: NeutralResource,
    pub state_hash: String,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResourceHistory {
    revisions: Vec<RevisionRecord>,
    current_revision: Option<u64>,
}

/// Per-resource ledger of immutable applied revisions and active release pointers.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevisionLedger {
    entries: BTreeMap<String, ResourceHistory>,
}

impl RevisionLedger {
    /// Create an empty revision ledger.
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the revision currently pointed to by the active release channel.
    pub fn current_revision(&self, id: &str) -> Option<&RevisionRecord> {
        let hist = self.entries.get(id)?;
        let cur = hist.current_revision?;
        hist.revisions.iter().find(|r| r.revision_id == cur)
    }

    /// Return all immutable revisions recorded for `id` in creation order.
    pub fn revisions(&self, id: &str) -> &[RevisionRecord] {
        self.entries.get(id).map_or(&[], |h| h.revisions.as_slice())
    }

    fn record_verified(&mut self, resource: &NeutralResource, state_hash: String) -> u64 {
        let hist = self.entries.entry(resource.id.clone()).or_default();
        let revision_id = (hist.revisions.len() as u64) + 1;
        hist.revisions.push(RevisionRecord {
            revision_id,
            resource: resource.clone(),
            state_hash,
        });
        hist.current_revision = Some(revision_id);
        revision_id
    }

    fn previous_revision(&self, id: &str) -> Result<(&RevisionRecord, u64), RollbackError> {
        let err = || RollbackError::NoPreviousRevision(id.into());
        let h = self.entries.get(id).ok_or_else(err)?;
        let cur = h.current_revision.ok_or_else(err)?;
        let pos = h
            .revisions
            .iter()
            .position(|r| r.revision_id == cur)
            .ok_or_else(err)?;
        Ok((&h.revisions[pos.checked_sub(1).ok_or_else(err)?], cur))
    }

    fn set_current_revision(&mut self, id: &str, rev_id: u64) {
        if let Some(hist) = self.entries.get_mut(id) {
            hist.current_revision = Some(rev_id);
        }
    }
}

/// Outcome of an apply that passed post-apply observed graph verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifiedApply {
    pub id: String,
    pub revision_id: u64,
    pub outcome: ApplyOutcome,
}

/// Result of re-observing a resource against its active revision pointer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriftReport {
    InSync,
    Drifted { expected: String, observed: String },
    Missing,
}

/// Outcome of rolling a resource's release pointer back to its previous revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RollbackOutcome {
    pub id: String,
    pub from_revision: u64,
    pub to_revision: u64,
    pub state_hash: String,
    pub outcome: ApplyOutcome,
}

/// Typed failure taxonomy for post-apply verification, drift checks, and rollback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RollbackError {
    Provider(ProviderError),
    PostApplyDrift {
        id: String,
        expected: String,
        observed: Option<String>,
    },
    NoPreviousRevision(String),
    UnknownResource(String),
}

impl From<ProviderError> for RollbackError {
    fn from(err: ProviderError) -> Self {
        Self::Provider(err)
    }
}

impl fmt::Display for RollbackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Provider(e) => write!(f, "{e}"),
            Self::PostApplyDrift {
                id,
                expected,
                observed,
            } => write!(
                f,
                "post-apply drift on '{id}': expected '{expected}', observed {}",
                observed.as_deref().unwrap_or("<missing>")
            ),
            Self::NoPreviousRevision(id) => write!(f, "resource '{id}' has no previous revision"),
            Self::UnknownResource(id) => write!(f, "resource '{id}' is not in revision ledger"),
        }
    }
}

impl std::error::Error for RollbackError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Provider(e) => Some(e),
            _ => None,
        }
    }
}

impl From<RollbackError> for ForjarError {
    fn from(err: RollbackError) -> Self {
        match err {
            RollbackError::Provider(e) => e.into(),
            RollbackError::PostApplyDrift { .. } => Self::other(err.to_string()),
            RollbackError::NoPreviousRevision(_) | RollbackError::UnknownResource(_) => {
                Self::validation(err.to_string())
            }
        }
    }
}

fn verify_observed_hash(
    provider: &dyn Provider,
    id: &str,
    expected: &str,
) -> Result<(), RollbackError> {
    let observed = provider.observe(id)?.map(|s| s.state_hash);
    if observed.as_deref() == Some(expected) {
        return Ok(());
    }
    Err(RollbackError::PostApplyDrift {
        id: id.into(),
        expected: expected.into(),
        observed,
    })
}

/// Apply `resource`, re-observe to verify the observed graph matches the applied
/// `state_hash`, and advance the ledger pointer only after verification passes.
pub fn apply_and_verify(
    provider: &dyn Provider,
    resource: &NeutralResource,
    ledger: &mut RevisionLedger,
) -> Result<VerifiedApply, RollbackError> {
    let outcome = provider.apply(resource)?;
    verify_observed_hash(provider, &resource.id, &outcome.state_hash)?;
    let revision_id = ledger.record_verified(resource, outcome.state_hash.clone());
    Ok(VerifiedApply {
        id: resource.id.clone(),
        revision_id,
        outcome,
    })
}

/// Re-observe `id` via `provider` and compare its hash against the active revision pointer.
pub fn check_observed_drift(
    provider: &dyn Provider,
    ledger: &RevisionLedger,
    id: &str,
) -> Result<DriftReport, RollbackError> {
    let cur = ledger
        .current_revision(id)
        .ok_or_else(|| RollbackError::UnknownResource(id.into()))?;
    match provider.observe(id)? {
        None => Ok(DriftReport::Missing),
        Some(obs) if obs.state_hash == cur.state_hash => Ok(DriftReport::InSync),
        Some(obs) => Ok(DriftReport::Drifted {
            expected: cur.state_hash.clone(),
            observed: obs.state_hash,
        }),
    }
}

/// Roll back `id` to its previous immutable revision, re-applying and re-verifying
/// via `provider.observe` before moving the active pointer back.
pub fn rollback(
    provider: &dyn Provider,
    ledger: &mut RevisionLedger,
    id: &str,
) -> Result<RollbackOutcome, RollbackError> {
    let (prev, from_revision) = ledger.previous_revision(id)?;
    let prev = prev.clone();
    let outcome = provider.apply(&prev.resource)?;
    verify_observed_hash(provider, id, &prev.state_hash)?;
    ledger.set_current_revision(id, prev.revision_id);
    Ok(RollbackOutcome {
        id: id.into(),
        from_revision,
        to_revision: prev.revision_id,
        state_hash: prev.state_hash,
        outcome,
    })
}

#[cfg(test)]
mod tests {
    use super::RollbackError as RE;
    use super::*;
    use crate::core::error::ErrorClass;
    use crate::core::neutral::{
        Capability, DestroyOutcome, FakeProvider, NeutralSpec, ObservedState, RenderedResource,
    };
    use crate::core::types::neutral_types::FunctionSpec;
    use std::cell::Cell;
    use std::error::Error;

    fn fn_res(id: &str, mem: u32) -> NeutralResource {
        let spec = FunctionSpec {
            fn_memory_mb: Some(mem),
            ..Default::default()
        };
        NeutralResource {
            id: id.into(),
            spec: NeutralSpec::Function(spec),
        }
    }

    fn cur_rev(l: &RevisionLedger, id: &str) -> Option<u64> {
        l.current_revision(id).map(|r| r.revision_id)
    }

    #[derive(Clone, Copy)]
    enum Fault {
        None,
        Missing,
        Mismatched,
        ReadError,
    }

    struct FaultyProvider(FakeProvider, Cell<Fault>);

    impl Provider for FaultyProvider {
        fn name(&self) -> &str {
            self.0.name()
        }
        fn supports(&self, c: Capability) -> bool {
            self.0.supports(c)
        }
        fn render(&self, r: &NeutralResource) -> Result<Vec<RenderedResource>, ProviderError> {
            self.0.render(r)
        }
        fn apply(&self, r: &NeutralResource) -> Result<ApplyOutcome, ProviderError> {
            self.0.apply(r)
        }
        fn destroy(&self, id: &str) -> Result<DestroyOutcome, ProviderError> {
            self.0.destroy(id)
        }
        fn observe(&self, id: &str) -> Result<Option<ObservedState>, ProviderError> {
            match self.1.get() {
                Fault::None => self.0.observe(id),
                Fault::Missing => Ok(None),
                Fault::Mismatched => Ok(Some(ObservedState {
                    state_hash: "bad".into(),
                    attributes: serde_json::json!({}),
                })),
                Fault::ReadError => Err(ProviderError::Backend("read fail".into())),
            }
        }
    }

    fn assert_err(err: RE, has_src: bool, needle: &str, class: ErrorClass) {
        assert_eq!(err.source().is_some(), has_src);
        assert!(err.to_string().contains(needle));
        assert_eq!(ForjarError::from(err).class(), class);
    }

    #[test]
    fn apply_v1_v2_and_rollback_restores_v1() {
        let (p, mut l) = (FakeProvider::default(), RevisionLedger::new());
        let a1 = apply_and_verify(&p, &fn_res("h", 256), &mut l).expect("v1");
        let a2 = apply_and_verify(&p, &fn_res("h", 512), &mut l).expect("v2");
        assert_eq!((a1.revision_id, a2.revision_id), (1, 2));
        assert_eq!((l.revisions("h").len(), cur_rev(&l, "h")), (2, Some(2)));
        assert_ne!(a1.outcome.state_hash, a2.outcome.state_hash);

        let rb = rollback(&p, &mut l, "h").expect("rollback");
        assert_eq!((rb.from_revision, rb.to_revision), (2, 1));
        assert_eq!(cur_rev(&l, "h"), Some(1));
        assert_eq!(rb.state_hash, a1.outcome.state_hash);
        let obs = p.observe("h").expect("obs").map(|o| o.state_hash);
        assert_eq!(obs, Some(a1.outcome.state_hash));
        assert_eq!(check_observed_drift(&p, &l, "h"), Ok(DriftReport::InSync));
        let e = rollback(&p, &mut l, "h").expect_err("no prev");
        assert!(matches!(e, RE::NoPreviousRevision(_)));
    }

    #[test]
    fn injected_drift_missing_and_single_rev_errors() {
        let (p, mut l) = (FakeProvider::default(), RevisionLedger::new());
        assert!(l.revisions("g").is_empty());
        let e1 = rollback(&p, &mut l, "g").expect_err("unknown");
        let e2 = check_observed_drift(&p, &l, "g").expect_err("unknown");
        assert!(matches!(e1, RE::NoPreviousRevision(_)));
        assert!(matches!(e2, RE::UnknownResource(_)));

        let a1 = apply_and_verify(&p, &fn_res("d", 256), &mut l).expect("v1");
        let e3 = rollback(&p, &mut l, "d").expect_err("single rev");
        assert!(matches!(e3, RE::NoPreviousRevision(_)));
        assert_eq!(check_observed_drift(&p, &l, "d"), Ok(DriftReport::InSync));

        p.inject_drift("d", serde_json::json!({"mem": 1024}))
            .expect("drift");
        let rep = check_observed_drift(&p, &l, "d").expect("report");
        assert!(matches!(rep, DriftReport::Drifted { expected, observed }
            if expected == a1.outcome.state_hash && observed != expected));
        p.destroy("d").expect("destroy");
        assert_eq!(check_observed_drift(&p, &l, "d"), Ok(DriftReport::Missing));
    }

    #[test]
    fn post_apply_observation_failure_blocks_pointer_advance() {
        let (fake, mut l) = (FakeProvider::default(), RevisionLedger::new());
        fake.fail_reads.set(true);
        let (v1, v2) = (fn_res("f", 256), fn_res("f", 512));
        let e = apply_and_verify(&fake, &v1, &mut l).expect_err("read fail");
        assert!(matches!(e, RE::Provider(ProviderError::Backend(_))));
        assert_eq!(cur_rev(&l, "f"), None);

        let fp = FaultyProvider(FakeProvider::default(), Cell::new(Fault::None));
        let a1 = apply_and_verify(&fp, &v1, &mut l).expect("v1");
        assert_eq!(a1.revision_id, 1);
        for (fault, is_drift) in [
            (Fault::Missing, true),
            (Fault::Mismatched, true),
            (Fault::ReadError, false),
        ] {
            fp.1.set(fault);
            let err = apply_and_verify(&fp, &v2, &mut l).expect_err("must fail");
            assert_eq!(matches!(err, RE::PostApplyDrift { .. }), is_drift);
            assert_eq!(cur_rev(&l, "f"), Some(1));
        }
    }

    #[test]
    fn error_display_source_and_forjar_mapping() {
        let pe = RE::from(ProviderError::Backend("down".into()));
        assert_err(pe, true, "down", ErrorClass::Connection);
        let drift = RE::PostApplyDrift {
            id: "f".into(),
            expected: "a".into(),
            observed: None,
        };
        assert_err(drift, false, "<missing>", ErrorClass::Other);
        let np = RE::NoPreviousRevision("f".into());
        assert_err(np, false, "no previous revision", ErrorClass::Validation);
        let uk = RE::UnknownResource("f".into());
        assert_err(uk, false, "not in revision ledger", ErrorClass::Validation);
    }

    #[test]
    fn rollback_structs_deny_unknown_fields() {
        fn assert_strict<
            T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
        >(
            item: &T,
            extra_key: &str,
        ) {
            let val = serde_json::to_value(item).expect("serialize");
            assert_eq!(
                serde_json::from_value::<T>(val.clone()).expect("roundtrip"),
                *item
            );
            let mut bad = val;
            bad[extra_key] = serde_json::json!(true);
            assert!(serde_json::from_value::<T>(bad)
                .unwrap_err()
                .to_string()
                .contains(extra_key));
        }

        let (p, mut l) = (FakeProvider::default(), RevisionLedger::new());
        let v1 = apply_and_verify(&p, &fn_res("s", 256), &mut l).expect("v1");
        apply_and_verify(&p, &fn_res("s", 512), &mut l).expect("v2");
        let rb = rollback(&p, &mut l, "s").expect("rollback");
        let rec = l.revisions("s")[0].clone();
        assert_strict(&rec, "extra_record");
        assert_strict(&v1, "extra_verified");
        assert_strict(&rb, "extra_outcome");
        assert_strict(&l, "extra_ledger");

        // Private per-resource history is reached through the ledger JSON.
        let mut val = serde_json::to_value(&l).expect("serialize ledger");
        val["entries"]["s"]["extra_history"] = serde_json::json!(true);
        let err = serde_json::from_value::<RevisionLedger>(val).unwrap_err();
        assert!(err.to_string().contains("extra_history"));
    }

    #[test]
    fn previous_revision_steps_back_one_from_each_pointer() {
        let (p, mut l) = (FakeProvider::default(), RevisionLedger::new());
        for mem in [256, 512, 1024] {
            apply_and_verify(&p, &fn_res("h", mem), &mut l).expect("apply");
        }
        assert_eq!(cur_rev(&l, "h"), Some(3));
        let (prev, cur) = l.previous_revision("h").expect("previous of 3");
        assert_eq!((prev.revision_id, cur), (2, 3));

        l.set_current_revision("h", 2);
        let (prev, cur) = l.previous_revision("h").expect("previous of 2");
        assert_eq!((prev.revision_id, cur), (1, 2));

        l.set_current_revision("h", 1);
        assert!(matches!(
            l.previous_revision("h"),
            Err(RE::NoPreviousRevision(_))
        ));
    }

    #[test]
    fn previous_revision_is_an_error_for_unknown_id_and_missing_pointer() {
        let (p, mut l) = (FakeProvider::default(), RevisionLedger::new());
        apply_and_verify(&p, &fn_res("h", 256), &mut l).expect("v1");
        assert!(matches!(
            l.previous_revision("other"),
            Err(RE::NoPreviousRevision(id)) if id == "other"
        ));
        l.entries.get_mut("h").expect("history").current_revision = None;
        assert!(matches!(
            l.previous_revision("h"),
            Err(RE::NoPreviousRevision(id)) if id == "h"
        ));
    }
}
