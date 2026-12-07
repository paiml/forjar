//! FJ-SERVERLESS-001 W03: provider seam and registry.
//!
//! Resolves neutral [`ResourceType`]s and [`NeutralResource`]s to registered
//! [`Provider`] implementations without coupling `forjar` core to any cloud SDK.

use super::{Capability, NeutralResource, Provider, ProviderError};
use crate::core::types::ResourceType;
use std::collections::BTreeMap;

/// Map a neutral [`ResourceType`] to its base [`Capability`], rejecting non-neutral types.
pub fn base_capability(kind: &ResourceType) -> Result<Capability, ProviderError> {
    match kind {
        ResourceType::Function => Ok(Capability::Function),
        ResourceType::Queue => Ok(Capability::Queue),
        ResourceType::Workflow => Ok(Capability::Workflow),
        ResourceType::ServiceIdentity => Ok(Capability::ServiceIdentity),
        ResourceType::LogSink => Ok(Capability::LogSink),
        other => Err(ProviderError::UnsupportedResourceType(other.clone())),
    }
}

fn check_capabilities(p: &dyn Provider, caps: &[Capability]) -> Result<(), ProviderError> {
    for &cap in caps {
        if !p.supports(cap) {
            return Err(ProviderError::UnsupportedCapability(p.name().into(), cap));
        }
    }
    Ok(())
}

/// Deterministic registry resolving neutral resources to [`Provider`] backends.
#[derive(Default)]
pub struct ProviderRegistry {
    providers: BTreeMap<String, Box<dyn Provider>>,
}

impl ProviderRegistry {
    /// Create an empty provider registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of registered providers.
    pub fn len(&self) -> usize {
        self.providers.len()
    }

    /// Returns `true` when no providers are registered.
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }

    /// Registered provider names in deterministic lexical order.
    pub fn names(&self) -> Vec<&str> {
        self.providers.keys().map(String::as_str).collect()
    }

    /// Register a provider under its [`Provider::name`], rejecting empty, padded, or duplicate names.
    pub fn register(&mut self, provider: Box<dyn Provider>) -> Result<(), ProviderError> {
        let name = provider.name();
        if name.is_empty() || name.trim() != name {
            return Err(ProviderError::InvalidResource(
                "empty or padded provider name".into(),
            ));
        }
        if self.providers.contains_key(name) {
            return Err(ProviderError::DuplicateProvider(name.into()));
        }
        self.providers.insert(name.into(), provider);
        Ok(())
    }

    /// Look up a registered provider by exact name.
    pub fn resolve_by_name(&self, name: &str) -> Result<&dyn Provider, ProviderError> {
        self.providers
            .get(name)
            .map(Box::as_ref)
            .ok_or_else(|| ProviderError::UnknownProvider(name.into()))
    }

    /// Resolve a provider for a neutral [`ResourceType`], optionally preferring a named provider.
    pub fn resolve_for_type(
        &self,
        kind: ResourceType,
        preferred: Option<&str>,
    ) -> Result<&dyn Provider, ProviderError> {
        let cap = base_capability(&kind)?;
        self.resolve_for_capabilities(&[cap], preferred)
    }

    /// Resolve a provider capable of handling every required capability of `res`.
    pub fn resolve_for_resource(
        &self,
        res: &NeutralResource,
    ) -> Result<&dyn Provider, ProviderError> {
        self.resolve_for_resource_with(res, None)
    }

    /// Resolve a provider for `res`, optionally pinning to a named provider.
    pub fn resolve_for_resource_with(
        &self,
        res: &NeutralResource,
        preferred: Option<&str>,
    ) -> Result<&dyn Provider, ProviderError> {
        if res.id.trim().is_empty() {
            return Err(ProviderError::InvalidResource("empty id".into()));
        }
        let caps = res.spec.required_capabilities();
        self.resolve_for_capabilities(&caps, preferred)
    }

    fn resolve_for_capabilities(
        &self,
        caps: &[Capability],
        preferred: Option<&str>,
    ) -> Result<&dyn Provider, ProviderError> {
        if let Some(name) = preferred {
            let p = self.resolve_by_name(name)?;
            check_capabilities(p, caps)?;
            return Ok(p);
        }
        for provider in self.providers.values() {
            if caps.iter().all(|&c| provider.supports(c)) {
                return Ok(provider.as_ref());
            }
        }
        Err(ProviderError::NoMatchingProvider(caps.to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::{ErrorClass, ForjarError};
    use crate::core::neutral::{
        ApplyOutcome, DestroyOutcome, FakeProvider, ObservedState, RenderedResource,
    };
    use crate::core::types::PlanAction;
    use Capability as C;
    use ProviderError as E;
    use ResourceType as RT;

    struct NamedFake {
        name: &'static str,
        inner: FakeProvider,
    }

    impl NamedFake {
        fn new(name: &'static str, denied: Vec<C>) -> Self {
            Self {
                name,
                inner: FakeProvider {
                    denied,
                    ..FakeProvider::default()
                },
            }
        }
    }

    impl Provider for NamedFake {
        fn name(&self) -> &str {
            self.name
        }
        fn supports(&self, cap: C) -> bool {
            self.inner.supports(cap)
        }
        fn render(&self, r: &NeutralResource) -> Result<Vec<RenderedResource>, E> {
            self.inner.render(r)
        }
        fn observe(&self, id: &str) -> Result<Option<ObservedState>, E> {
            self.inner.observe(id)
        }
        fn apply(&self, r: &NeutralResource) -> Result<ApplyOutcome, E> {
            self.inner.apply(r)
        }
        fn destroy(&self, id: &str) -> Result<DestroyOutcome, E> {
            self.inner.destroy(id)
        }
    }

    fn mk(id: &str, yaml: &str) -> NeutralResource {
        NeutralResource {
            id: id.into(),
            spec: serde_yaml_ng::from_str(yaml).expect(id),
        }
    }

    #[test]
    fn resolves_fake_provider_for_all_neutral_resource_types() {
        let mut reg = ProviderRegistry::new();
        assert!(reg.is_empty());
        reg.register(Box::new(FakeProvider::default()))
            .expect("register fake");
        assert_eq!(reg.len(), 1);
        assert_eq!(reg.names(), vec!["fake"]);

        for kind in [
            RT::Function,
            RT::Queue,
            RT::Workflow,
            RT::ServiceIdentity,
            RT::LogSink,
        ] {
            assert_eq!(
                reg.resolve_for_type(kind.clone(), None)
                    .expect("def")
                    .name(),
                "fake"
            );
            assert_eq!(
                reg.resolve_for_type(kind, Some("fake"))
                    .expect("named")
                    .name(),
                "fake"
            );
        }
    }

    #[test]
    fn resolves_explicit_provider_name_vs_capability_match() {
        let mut reg = ProviderRegistry::new();
        reg.register(Box::new(NamedFake::new(
            "alpha",
            vec![C::Queue, C::PublicEndpoint],
        )))
        .expect("alpha");
        reg.register(Box::new(NamedFake::new("beta", vec![])))
            .expect("beta");
        assert_eq!(reg.names(), vec!["alpha", "beta"]);

        // Default lexical match vs capability match.
        assert_eq!(
            reg.resolve_for_type(RT::Function, None).expect("fn").name(),
            "alpha"
        );
        assert_eq!(
            reg.resolve_for_type(RT::Queue, None).expect("q").name(),
            "beta"
        );
        // Explicit provider overrides default lexical match.
        assert_eq!(
            reg.resolve_for_type(RT::Function, Some("beta"))
                .expect("beta")
                .name(),
            "beta"
        );
        // Resource requiring PublicEndpoint skips alpha and selects beta.
        let pub_fn = mk("rx", "type: function\nfn_endpoint: {public: true}");
        assert_eq!(
            reg.resolve_for_resource(&pub_fn).expect("pub").name(),
            "beta"
        );
        let err = reg
            .resolve_for_resource_with(&pub_fn, Some("alpha"))
            .err()
            .expect("denied");
        assert_eq!(
            err,
            E::UnsupportedCapability("alpha".into(), C::PublicEndpoint)
        );
    }

    #[test]
    fn refuses_non_neutral_resource_types() {
        let mut reg = ProviderRegistry::new();
        reg.register(Box::new(FakeProvider::default()))
            .expect("reg");
        for kind in [RT::File, RT::Package, RT::Service] {
            let err = reg
                .resolve_for_type(kind.clone(), None)
                .err()
                .expect("reject");
            assert_eq!(err, E::UnsupportedResourceType(kind));
            assert!(err.to_string().contains("not a neutral provider resource"));
            assert_eq!(ForjarError::from(err).class(), ErrorClass::Validation);
        }
    }

    #[test]
    fn refuses_unsupported_capability_on_restricted_fake_provider() {
        let mut reg = ProviderRegistry::new();
        let mut restricted = FakeProvider::default();
        restricted.denied.extend([C::Queue, C::DurableWorkflow]);
        reg.register(Box::new(restricted)).expect("reg");

        let by_name = reg
            .resolve_for_type(RT::Queue, Some("fake"))
            .err()
            .expect("q");
        assert_eq!(by_name, E::UnsupportedCapability("fake".into(), C::Queue));

        let by_cap = reg
            .resolve_for_type(RT::Queue, None)
            .err()
            .expect("no match");
        assert_eq!(by_cap, E::NoMatchingProvider(vec![C::Queue]));
        assert!(by_cap.to_string().contains("Queue"));

        let durable_wf = mk("router", "type: workflow\nwf_class: durable");
        let wf_err = reg.resolve_for_resource(&durable_wf).err().expect("wf");
        assert_eq!(
            wf_err,
            E::NoMatchingProvider(vec![C::Workflow, C::DurableWorkflow])
        );
        assert!(wf_err.to_string().contains("Workflow"));
        assert!(wf_err.to_string().contains("DurableWorkflow"));
    }

    #[test]
    fn refuses_empty_registry_and_split_capabilities() {
        let empty = ProviderRegistry::new();
        assert_eq!(
            empty.resolve_for_type(RT::Queue, None).err(),
            Some(E::NoMatchingProvider(vec![C::Queue]))
        );
        let q = mk("jobs", "type: queue");
        assert_eq!(
            empty.resolve_for_resource(&q).err(),
            Some(E::NoMatchingProvider(vec![C::Queue]))
        );

        let mut split = ProviderRegistry::new();
        split
            .register(Box::new(NamedFake::new("fn-only", vec![C::PublicEndpoint])))
            .expect("fn-only");
        split
            .register(Box::new(NamedFake::new("ep-only", vec![C::Function])))
            .expect("ep-only");
        let pub_fn = mk("rx", "type: function\nfn_endpoint: {public: true}");
        let err = split.resolve_for_resource(&pub_fn).err().expect("split");
        assert_eq!(
            err,
            E::NoMatchingProvider(vec![C::Function, C::PublicEndpoint])
        );
        let msg = err.to_string();
        assert!(msg.contains("Function") && msg.contains("PublicEndpoint"));
    }

    #[test]
    fn resolves_non_function_resource_and_maps_error_classes() {
        let mut reg = ProviderRegistry::new();
        reg.register(Box::new(NamedFake::new("basic", vec![C::OrderedQueue])))
            .expect("basic");
        reg.register(Box::new(NamedFake::new("fifo", vec![])))
            .expect("fifo");

        let plain_q = mk("events", "type: queue");
        assert_eq!(
            reg.resolve_for_resource(&plain_q).expect("plain").name(),
            "basic"
        );
        let ordered_q = mk("orders", "type: queue\nqueue_ordered: true");
        assert_eq!(
            reg.resolve_for_resource(&ordered_q)
                .expect("ordered")
                .name(),
            "fifo"
        );

        for err in [
            E::UnsupportedResourceType(RT::File),
            E::DuplicateProvider("dup".into()),
            E::UnknownProvider("missing".into()),
            E::NoMatchingProvider(vec![C::Queue]),
        ] {
            assert_eq!(ForjarError::from(err).class(), ErrorClass::Validation);
        }
    }

    #[test]
    fn refuses_duplicate_unknown_and_empty_names() {
        let mut reg = ProviderRegistry::new();
        for bad in ["", "   ", " aws ", "aws ", " aws"] {
            let err = reg
                .register(Box::new(NamedFake::new(bad, vec![])))
                .expect_err(bad);
            assert!(matches!(err, E::InvalidResource(_)));
        }

        reg.register(Box::new(FakeProvider::default()))
            .expect("first");
        let dup = reg
            .register(Box::new(FakeProvider::default()))
            .expect_err("dup");
        assert_eq!(dup, E::DuplicateProvider("fake".into()));
        assert!(dup.to_string().contains("already registered"));

        let unknown = reg.resolve_by_name("aws").err().expect("unknown");
        assert_eq!(unknown, E::UnknownProvider("aws".into()));
        assert!(unknown.to_string().contains("not registered"));

        let unk_type = reg
            .resolve_for_type(RT::Function, Some("gcp"))
            .err()
            .expect("gcp");
        assert_eq!(unk_type, E::UnknownProvider("gcp".into()));

        let id_err = reg
            .resolve_for_resource(&mk(" ", "type: log_sink"))
            .err()
            .expect("id");
        assert!(matches!(id_err, E::InvalidResource(_)));
    }

    #[test]
    fn end_to_end_seam_plan_apply_observe_noop() {
        let mut reg = ProviderRegistry::new();
        reg.register(Box::new(FakeProvider::default()))
            .expect("reg");
        let res = mk(
            "webhook-rx",
            "type: function\nfn_name: gh-rx\nfn_memory_mb: 256\nfn_endpoint: {public: true}",
        );
        let p = reg.resolve_for_resource(&res).expect("resolve via seam");
        assert_eq!(p.name(), "fake");

        let p1 = p.plan(&res).expect("plan create");
        assert_eq!(p1.action, PlanAction::Create);
        assert_eq!(p1.rendered.len(), 2);

        let applied = p.apply(&res).expect("apply create");
        assert_eq!(applied.action, PlanAction::Create);
        assert_eq!(applied.writes, 2);
        assert_eq!(applied.state_hash, p1.desired_hash);

        let obs = p.observe("webhook-rx").expect("observe").expect("present");
        assert_eq!(obs.state_hash, applied.state_hash);

        let p2 = p.plan(&res).expect("plan noop");
        assert_eq!(p2.action, PlanAction::NoOp);
        assert_eq!(
            p2.observed_hash.as_deref(),
            Some(applied.state_hash.as_str())
        );
    }
}
