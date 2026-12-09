//! FJ-SERVERLESS-001 W26: redelivery reconciler for failed GitHub webhook deliveries
//! (spec §10.1 W26).

use crate::core::error::ForjarError;
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fmt;

/// One recorded GitHub webhook delivery entry.
///
/// This is forjar's normalized record, not the GitHub REST wire shape (the field
/// names `status_code` and `delivered_at_s` are forjar's). No adapter from GitHub
/// JSON exists in this crate yet; one must map wire fields into it explicitly
/// before real GitHub payloads are parsed, because strict parsing rejects them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebhookDelivery {
    pub id: String,
    pub guid: String,
    pub status_code: u16,
    pub redelivery: bool,
    pub delivered_at_s: u64,
}

impl WebhookDelivery {
    /// Returns `true` when the HTTP status code is in the 2xx success range.
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status_code)
    }
}

/// Typed failure taxonomy for webhook redelivery reconciliation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RedeliveryError {
    Api(String),
    InvalidHookId,
}

impl fmt::Display for RedeliveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Api(msg) => write!(f, "github deliveries api error: {msg}"),
            Self::InvalidHookId => write!(f, "invalid webhook hook_id: must be non-zero"),
        }
    }
}

impl std::error::Error for RedeliveryError {}

impl From<RedeliveryError> for ForjarError {
    fn from(err: RedeliveryError) -> Self {
        match &err {
            RedeliveryError::Api(_) => Self::connection(err.to_string()),
            RedeliveryError::InvalidHookId => Self::validation(err.to_string()),
        }
    }
}

/// Minimal GitHub webhook deliveries API contract used by the redelivery reconciler.
pub trait GitHubDeliveriesApi {
    fn list_deliveries(
        &self,
        hook_id: u64,
        since_s: u64,
    ) -> Result<Vec<WebhookDelivery>, RedeliveryError>;

    fn request_redelivery(&self, hook_id: u64, delivery_id: &str) -> Result<(), RedeliveryError>;
}

/// Deterministic in-memory GitHub deliveries API fake with fault injection.
#[derive(Debug, Default)]
pub struct FakeGitHubDeliveriesApi {
    deliveries: RefCell<Vec<WebhookDelivery>>,
    pub fail_list: Cell<bool>,
    pub fail_redeliver_ids: RefCell<BTreeSet<String>>,
    requested_redeliveries: RefCell<Vec<String>>,
}

impl FakeGitHubDeliveriesApi {
    /// Create a fake API pre-populated with `deliveries`.
    pub fn new(deliveries: Vec<WebhookDelivery>) -> Self {
        Self {
            deliveries: RefCell::new(deliveries),
            ..Default::default()
        }
    }

    /// Append a delivery record (e.g. a subsequent successful retry).
    pub fn push_delivery(&self, delivery: WebhookDelivery) {
        self.deliveries.borrow_mut().push(delivery);
    }

    /// Return the exact delivery IDs for which redelivery succeeded, in call order.
    pub fn requested_ids(&self) -> Vec<String> {
        self.requested_redeliveries.borrow().clone()
    }
}

impl GitHubDeliveriesApi for FakeGitHubDeliveriesApi {
    fn list_deliveries(
        &self,
        hook_id: u64,
        since_s: u64,
    ) -> Result<Vec<WebhookDelivery>, RedeliveryError> {
        if hook_id == 0 {
            return Err(RedeliveryError::InvalidHookId);
        }
        if self.fail_list.get() {
            return Err(RedeliveryError::Api("list_deliveries failed".into()));
        }
        Ok(self
            .deliveries
            .borrow()
            .iter()
            .filter(|d| d.delivered_at_s >= since_s)
            .cloned()
            .collect())
    }

    fn request_redelivery(&self, hook_id: u64, delivery_id: &str) -> Result<(), RedeliveryError> {
        if hook_id == 0 {
            return Err(RedeliveryError::InvalidHookId);
        }
        if self.fail_redeliver_ids.borrow().contains(delivery_id) {
            return Err(RedeliveryError::Api(format!(
                "redelivery failed for delivery '{delivery_id}'"
            )));
        }
        self.requested_redeliveries
            .borrow_mut()
            .push(delivery_id.to_string());
        Ok(())
    }
}

/// Idempotency state carried across redelivery reconciliation ticks.
///
/// Callers hold it in memory today: nothing in this crate serializes it to disk,
/// so `deny_unknown_fields` only affects in-process round trips. If persistence
/// is added, a field addition needs a versioned migration, since older readers
/// will reject the new key.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReconcileState {
    pub seen_guids: BTreeSet<String>,
    pub redelivered_ids: BTreeSet<String>,
}

/// Summary counters for one reconciliation tick.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReconcileReport {
    pub inspected: usize,
    pub succeeded: usize,
    pub redelivered: usize,
    pub skipped: usize,
}

fn should_redeliver(delivery: &WebhookDelivery, state: &ReconcileState) -> bool {
    !delivery.is_success()
        && !state.seen_guids.contains(&delivery.guid)
        && !state.redelivered_ids.contains(&delivery.id)
}

/// List deliveries since `since_s` and request redelivery at most once for each
/// failed delivery whose `guid` has not yet succeeded.
pub fn reconcile_failed_deliveries(
    api: &dyn GitHubDeliveriesApi,
    hook_id: u64,
    since_s: u64,
    state: &mut ReconcileState,
) -> Result<ReconcileReport, RedeliveryError> {
    if hook_id == 0 {
        return Err(RedeliveryError::InvalidHookId);
    }
    let deliveries = api.list_deliveries(hook_id, since_s)?;
    let mut report = ReconcileReport {
        inspected: deliveries.len(),
        ..Default::default()
    };
    for delivery in &deliveries {
        if delivery.is_success() {
            state.seen_guids.insert(delivery.guid.clone());
            report.succeeded += 1;
        }
    }
    for delivery in &deliveries {
        if delivery.is_success() {
            continue;
        }
        if !should_redeliver(delivery, state) {
            report.skipped += 1;
            continue;
        }
        api.request_redelivery(hook_id, &delivery.id)?;
        state.redelivered_ids.insert(delivery.id.clone());
        report.redelivered += 1;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::ErrorClass;

    fn delivery(id: &str, guid: &str, status_code: u16, delivered_at_s: u64) -> WebhookDelivery {
        WebhookDelivery {
            id: id.into(),
            guid: guid.into(),
            status_code,
            redelivery: false,
            delivered_at_s,
        }
    }

    #[test]
    fn missed_deliveries_redelivered_once_and_second_tick_is_noop() {
        let api = FakeGitHubDeliveriesApi::new(vec![
            delivery("old-1", "g-old", 500, 50),
            delivery("d-500", "g-1", 500, 100),
            delivery("d-502", "g-2", 502, 110),
        ]);
        let mut state = ReconcileState::default();

        let first = reconcile_failed_deliveries(&api, 42, 100, &mut state).expect("first tick");
        assert_eq!(
            first,
            ReconcileReport {
                inspected: 2,
                succeeded: 0,
                redelivered: 2,
                skipped: 0,
            }
        );
        assert_eq!(api.requested_ids(), vec!["d-500", "d-502"]);

        let second = reconcile_failed_deliveries(&api, 42, 100, &mut state).expect("second tick");
        assert_eq!(
            second,
            ReconcileReport {
                inspected: 2,
                succeeded: 0,
                redelivered: 0,
                skipped: 2,
            }
        );
        assert_eq!(api.requested_ids(), vec!["d-500", "d-502"]);
    }

    #[test]
    fn succeeded_or_retried_guid_is_not_redelivered() {
        let mut retry_ok = delivery("d-2", "g-retried", 200, 120);
        retry_ok.redelivery = true;
        let api = FakeGitHubDeliveriesApi::new(vec![
            delivery("d-ok", "g-ok", 202, 100),
            delivery("d-1", "g-retried", 500, 110),
            retry_ok,
        ]);
        let mut state = ReconcileState::default();

        let rep = reconcile_failed_deliveries(&api, 7, 100, &mut state).expect("reconcile");
        assert_eq!(
            rep,
            ReconcileReport {
                inspected: 3,
                succeeded: 2,
                redelivered: 0,
                skipped: 1,
            }
        );
        assert!(api.requested_ids().is_empty());
        assert!(state.seen_guids.contains("g-ok"));
        assert!(state.seen_guids.contains("g-retried"));

        // Later failed delivery with an already-seen guid is also skipped.
        api.push_delivery(delivery("d-3", "g-ok", 503, 130));
        let rep2 = reconcile_failed_deliveries(&api, 7, 130, &mut state).expect("tick 2");
        assert_eq!(rep2.redelivered, 0);
        assert_eq!(rep2.skipped, 1);
        assert!(api.requested_ids().is_empty());
    }

    #[test]
    fn invalid_hook_id_and_api_faults_fail_loudly_without_recording_state() {
        let api = FakeGitHubDeliveriesApi::new(vec![delivery("d-fail", "g-f", 500, 100)]);
        let mut state = ReconcileState::default();

        assert_eq!(
            reconcile_failed_deliveries(&api, 0, 100, &mut state),
            Err(RedeliveryError::InvalidHookId)
        );
        assert_eq!(
            api.list_deliveries(0, 100),
            Err(RedeliveryError::InvalidHookId)
        );
        assert_eq!(
            api.request_redelivery(0, "d-fail"),
            Err(RedeliveryError::InvalidHookId)
        );

        api.fail_list.set(true);
        let list_err = reconcile_failed_deliveries(&api, 9, 100, &mut state).expect_err("list");
        assert!(matches!(list_err, RedeliveryError::Api(_)));
        assert!(state.redelivered_ids.is_empty());
        api.fail_list.set(false);

        api.fail_redeliver_ids.borrow_mut().insert("d-fail".into());
        let redeliv_err =
            reconcile_failed_deliveries(&api, 9, 100, &mut state).expect_err("redeliver");
        assert!(matches!(redeliv_err, RedeliveryError::Api(_)));
        assert!(state.redelivered_ids.is_empty());
        assert!(api.requested_ids().is_empty());

        // Clearing the fault allows the subsequent retry to succeed.
        api.fail_redeliver_ids.borrow_mut().clear();
        let rep = reconcile_failed_deliveries(&api, 9, 100, &mut state).expect("retry ok");
        assert_eq!(rep.redelivered, 1);
        assert_eq!(api.requested_ids(), vec!["d-fail"]);
        assert!(state.redelivered_ids.contains("d-fail"));
    }

    #[test]
    fn error_display_and_forjar_error_mapping() {
        let api_err = RedeliveryError::Api("503 unavailable".into());
        assert!(api_err.to_string().contains("503 unavailable"));
        let fj_api = ForjarError::from(api_err);
        assert_eq!(fj_api.class(), ErrorClass::Connection);

        let hook_err = RedeliveryError::InvalidHookId;
        assert!(hook_err.to_string().contains("hook_id"));
        let fj_hook = ForjarError::from(hook_err);
        assert_eq!(fj_hook.class(), ErrorClass::Validation);
    }

    #[test]
    fn redelivery_structs_deny_unknown_fields() {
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

        let mut state = ReconcileState::default();
        state.seen_guids.insert("g-1".into());
        let report = ReconcileReport {
            inspected: 2,
            ..Default::default()
        };
        assert_strict(&delivery("d-1", "g-1", 500, 10), "extra_delivery");
        assert_strict(&state, "extra_state");
        assert_strict(&report, "extra_report");
    }
}
