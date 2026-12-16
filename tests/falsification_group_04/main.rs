//! Consolidated integration test harness (group 04: final 13 standalone test modules).
//! Reduces Cargo integration test binary link count by 12 with exact test parity.

mod cli_merge_queue;
mod contract_traits;
mod gate_comply_cli;
mod gate_verify_proof_cli;
mod host_metrics_apply;
mod integration_compliance_gate;
mod integration_event_driven;
mod integration_plugin_lifecycle;
mod integration_promotion_pipeline;
mod lock_quinn_proto_advisories;
mod pool_plan_cli;
mod resource_type_cli_output;
mod resource_type_spelling;
