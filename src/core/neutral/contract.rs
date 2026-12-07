//! Reusable provider contract test suite (FJ-SERVERLESS-001 W02, C-09).

use super::{NeutralResource as Res, NeutralSpec, Provider, ProviderError as E};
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
    ensure(p1.action == A::Create && p1.observed_hash.is_none(), "c")?;
    let a1 = p.apply(&v1)?;
    ensure(a1.action == A::Create && a1.writes > 0, "apply")?;
    ensure(a1.state_hash == p1.desired_hash, "hash")?;
    ensure(p.plan(&v1)?.action == A::NoOp, "noop")?;
    let a2 = p.apply(&v1)?;
    ensure(a2.action == A::NoOp && a2.writes == 0, "0w")?;
    let obs = p.observe(id)?.map(|o| o.state_hash);
    ensure(obs.as_deref() == Some(&a1.state_hash), "observe")?;
    Ok(a1.state_hash)
}

fn verify_update_destroy(p: &dyn Provider, id: &str, h1: &str) -> Result<(), E> {
    let v2 = fn_res(id, 512);
    let p3 = p.plan(&v2)?;
    ensure(p3.action == A::Update && p3.desired_hash != h1, "upd")?;
    let a3 = p.apply(&v2)?;
    ensure(
        a3.action == A::Update && a3.state_hash == p3.desired_hash,
        "u",
    )?;
    ensure(p.plan(&v2)?.action == A::NoOp, "post-update noop")?;
    ensure(p.destroy(id)?.0 && p.observe(id)?.is_none(), "destroy")?;
    let bad = p.plan(&fn_res("", 1));
    ensure(matches!(bad, Err(E::InvalidResource(_))), "bad")?;
    ensure(matches!(p.destroy(id), Err(E::NotFound(_))), "miss")
}

/// Run the full neutral [`Provider`] lifecycle contract against any implementation.
pub fn run_provider_contract_suite(provider: &dyn Provider) -> Result<(), E> {
    let h = verify_create_idempotent(provider, "contract-fn")?;
    verify_update_destroy(provider, "contract-fn", &h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::{ErrorClass, ForjarError};
    use crate::core::neutral::{canonical_hash, Capability, FakeProvider};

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
        for (id, yaml, n) in [
            ("rx", "type: function\nfn_endpoint: {public: true}", 2),
            ("q", "type: queue\nqueue_ordered: true", 1),
            ("wf", "type: workflow\nwf_class: durable", 1),
            ("id", "type: service_identity", 1),
            ("l", "type: log_sink", 1),
        ] {
            let r = p.render(&mk(id, yaml)).expect(id);
            assert_eq!((r.len(), canonical_hash(&r)), (n, canonical_hash(&r)));
        }
        let mut lim = FakeProvider::default();
        lim.denied.push(Capability::PublicEndpoint);
        let rx = mk("rx", "type: function\nfn_endpoint: {public: true}");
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
        assert_eq!(p.apply(&q).expect("fix").state_hash, created.state_hash);
        let bad = ensure(false, "bad").expect_err("e");
        assert!(bad.to_string().contains("bad"));
        let miss = p.inject_drift("x", serde_json::json!({})).expect_err("nf");
        assert!(miss.to_string().contains("not found"));
        p.fail_reads.set(true);
        let err = p.observe("q").expect_err("read err");
        assert!(matches!(err, E::Backend(_)));
        assert_eq!(ForjarError::from(err).class(), ErrorClass::Connection);
        assert!(run_provider_contract_suite(&p).is_err());
    }
}
