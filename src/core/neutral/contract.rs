//! Reusable provider contract test suite (FJ-SERVERLESS-001 W02, C-09).

use super::{Capability, NeutralResource as Res, NeutralSpec, Provider, ProviderError as E};
use crate::core::types::neutral_types::FunctionSpec;
use crate::core::types::PlanAction as A;

fn ensure(cond: bool, msg: &str) -> Result<(), E> {
    if cond {
        Ok(())
    } else {
        Err(E::InvalidResource(msg.into()))
    }
}

fn fn_res(id: &str, mem: u32) -> Res {
    let f = FunctionSpec {
        fn_memory_mb: Some(mem),
        ..Default::default()
    };
    Res {
        id: id.into(),
        spec: NeutralSpec::Function(f),
    }
}

fn verify_create_idempotent(p: &dyn Provider, id: &str) -> Result<String, E> {
    let v1 = fn_res(id, 256);
    let p1 = p.plan(&v1)?;
    ensure(
        p1.action == A::Create && p1.observed_hash.is_none(),
        "expected create plan with no observed hash",
    )?;
    let a1 = p.apply(&v1)?;
    ensure(
        a1.action == A::Create && a1.writes > 0,
        "expected create apply with writes > 0",
    )?;
    ensure(
        a1.state_hash == p1.desired_hash,
        "expected apply state_hash to match desired_hash",
    )?;
    ensure(
        p.plan(&v1)?.action == A::NoOp,
        "expected no-op plan after create",
    )?;
    let a2 = p.apply(&v1)?;
    ensure(
        a2.action == A::NoOp && a2.writes == 0,
        "expected zero writes on idempotent apply",
    )?;
    let obs = p.observe(id)?.map(|o| o.state_hash);
    ensure(
        obs.as_deref() == Some(&a1.state_hash),
        "expected observe to return applied state_hash",
    )?;
    Ok(a1.state_hash)
}

fn verify_update_destroy(p: &dyn Provider, id: &str, h1: &str) -> Result<(), E> {
    let v2 = fn_res(id, 512);
    let p3 = p.plan(&v2)?;
    ensure(
        p3.action == A::Update && p3.desired_hash != h1,
        "expected update plan with new desired_hash",
    )?;
    let a3 = p.apply(&v2)?;
    ensure(
        a3.action == A::Update && a3.state_hash == p3.desired_hash,
        "expected update apply with matching state_hash",
    )?;
    ensure(a3.writes > 0, "expected update writes > 0")?;
    ensure(
        p.plan(&v2)?.action == A::NoOp,
        "expected no-op after update",
    )?;
    ensure(
        p.destroy(id)?.0 && p.observe(id)?.is_none(),
        "expected destroy to remove resource from observe",
    )?;
    let bad = p.plan(&fn_res("", 1));
    ensure(
        matches!(bad, Err(E::InvalidResource(_))),
        "expected empty id to return InvalidResource",
    )?;
    ensure(
        matches!(p.destroy(id), Err(E::NotFound(_))),
        "expected second destroy to return NotFound",
    )
}

/// Run the full neutral [`Provider`] lifecycle contract against any implementation.
pub fn run_provider_contract_suite(provider: &dyn Provider) -> Result<(), E> {
    let h = verify_create_idempotent(provider, "contract-fn")?;
    verify_update_destroy(provider, "contract-fn", &h)
}

/// Verify that `provider` rejects `resource` with [`ProviderError::UnsupportedCapability`]
/// for `expected` on both `render` and `plan`.
pub fn assert_rejects_unsupported_capability(
    provider: &dyn Provider,
    resource: &Res,
    expected: Capability,
) -> Result<(), E> {
    ensure(
        !provider.supports(expected),
        "provider unexpectedly advertises capability",
    )?;
    let render_err = provider.render(resource);
    ensure(
        matches!(render_err, Err(E::UnsupportedCapability(_, c)) if c == expected),
        "expected render to reject unsupported capability",
    )?;
    let plan_err = provider.plan(resource);
    ensure(
        matches!(plan_err, Err(E::UnsupportedCapability(_, c)) if c == expected),
        "expected plan to reject unsupported capability",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::{ErrorClass, ForjarError};
    use crate::core::neutral::{canonical_hash, FakeProvider};
    use std::collections::BTreeSet;

    fn mk(id: &str, yaml: &str) -> Res {
        let spec: NeutralSpec = serde_yaml_ng::from_str(yaml).expect(id);
        Res {
            id: id.into(),
            spec,
        }
    }

    #[test]
    fn fake_provider_passes_contract_suite() {
        let p = FakeProvider::default();
        assert_eq!(p.name(), "fake");
        run_provider_contract_suite(&p).expect("contract suite");
    }

    #[test]
    fn expansion_and_capabilities_for_all_neutral_types() {
        let p = FakeProvider::default();
        let cases = [
            ("rx", "type: function\nfn_endpoint: {public: true}", 2),
            ("q", "type: queue\nqueue_ordered: true", 1),
            ("wf", "type: workflow\nwf_class: durable", 1),
            ("id", "type: service_identity", 1),
            ("l", "type: log_sink", 1),
        ];
        let mut hashes = BTreeSet::new();
        for (id, yaml, n) in cases {
            let res = mk(id, yaml);
            let r = p.render(&res).expect(id);
            assert_eq!(r.len(), n);
            let r2 = p.render(&res).expect("render 2");
            let h1 = canonical_hash(&r).expect("h1");
            let h2 = canonical_hash(&r2).expect("h2");
            assert_eq!(h1, h2);
            hashes.insert(h1);
        }
        assert_eq!(
            hashes.len(),
            cases.len(),
            "distinct inputs must hash distinctly"
        );
        let mut lim = FakeProvider::default();
        lim.denied.push(Capability::PublicEndpoint);
        let rx = mk("rx", "type: function\nfn_endpoint: {public: true}");
        assert_rejects_unsupported_capability(&lim, &rx, Capability::PublicEndpoint)
            .expect("restricted provider rejects unsupported capability");
        assert!(
            assert_rejects_unsupported_capability(&p, &rx, Capability::PublicEndpoint).is_err()
        );
        let err = lim.plan(&rx).expect_err("missing cap");
        assert!(err.to_string().contains("PublicEndpoint"), "{err}");
        assert_eq!(ForjarError::from(err).class(), ErrorClass::Validation);
    }

    #[test]
    fn drift_converges_and_read_failure_propagates() {
        let p = FakeProvider::default();
        let q = mk("q", "type: queue");
        let created = p.apply(&q).expect("apply");
        p.inject_drift("q", serde_json::json!({"x": 1})).expect("d");
        assert_eq!(p.plan(&q).expect("plan").action, A::Update);
        let fixed = p.apply(&q).expect("fix");
        assert_eq!(fixed.state_hash, created.state_hash);
        let obs = p
            .observe("q")
            .expect("observe after fix")
            .expect("present after fix");
        assert_eq!(obs.state_hash, created.state_hash);
        assert_eq!(p.plan(&q).expect("plan after fix").action, A::NoOp);
        let miss = p.inject_drift("x", serde_json::json!({})).expect_err("nf");
        assert!(miss.to_string().contains("not found"));
        p.fail_reads.set(true);
        let err = p.observe("q").expect_err("read err");
        assert!(matches!(err, E::Backend(_)));
        assert_eq!(ForjarError::from(err).class(), ErrorClass::Connection);
        assert!(run_provider_contract_suite(&p).is_err());
    }
}
