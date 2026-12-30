//! Core infrastructure logic — types, parsing, resolution, planning, execution.

pub mod action_decide;
pub mod action_guard;
pub mod action_refusal;
pub mod ami_bake_plan;
pub mod cis_ubuntu_pack;
pub mod codegen;
pub mod compliance;
pub mod compliance_gate;
pub mod compliance_pack;
pub mod compliance_pack_builtin;
pub mod comply_judge;
pub mod conditions;
pub mod config_hash;
pub mod cron_source;
pub mod ephemeral;
pub mod error;
pub mod executor;
pub mod find_exclude;
pub mod find_query;
#[cfg(all(unix, feature = "db"))]
pub mod find_store;
pub mod find_walker;
pub mod gate_comply;
pub mod gate_comply_c3;
pub mod gate_comply_c4;
pub mod gate_comply_c6;
pub mod gate_comply_index;
pub mod gate_contract;
pub mod gate_depends;
pub mod gate_drift;
pub mod gate_falsifier;
pub mod gate_proof;
pub mod gate_run;
pub mod gate_score;
pub mod gate_token;
pub mod gate_verify;
pub mod gitenv;
pub mod hook_safety;
pub mod host_metrics;
pub mod host_observe;
pub mod inode_pressure;
pub mod key_source;
pub mod merge_queue;
pub mod metric_collector;
pub mod metric_source;
pub mod migrate;
pub mod neutral;
pub mod observation_mask;
pub mod observe;
pub mod parser;
pub mod plan_seal;
pub mod plan_selectors;
pub mod planner;
pub mod plugin_dispatch;
pub mod plugin_hot_reload;
pub mod plugin_loader;
pub mod plugin_runtime;
pub mod policy_boundary;
pub mod policy_coverage;
pub mod pool_interruption;
pub mod pool_jit;
pub mod pool_orphans;
pub mod pool_plan;
pub mod pool_reconcile;
pub mod promotion;
pub mod promotion_events;
pub mod prove;
pub mod purifier;
#[cfg(test)]
mod purifier_sec005_tests;
mod purifier_sec017;
pub mod quality_gate;
pub mod rdf;
pub mod recipe;
pub mod remediate;
pub mod replay_count;
pub mod resolver;
pub mod rollout;
pub mod rulebook_template;
pub mod rules_engine;
pub mod rules_runtime;
pub mod scoring;
pub mod script_secret_lint;
pub mod secret_audit;
pub mod secret_namespace;
pub mod secret_provider;
pub mod secrets;
pub mod security_scanner;
pub mod shacl;
pub mod shell_escape;
pub mod shell_growth;
pub mod shell_install;
pub mod shell_provider;
pub mod state;
pub mod state_encryption;
pub mod store;
pub mod strutil;
pub mod task;
#[cfg(test)]
mod tests_action_decide;
#[cfg(test)]
mod tests_action_guard;
#[cfg(test)]
mod tests_action_guard_format;
#[cfg(test)]
mod tests_action_refusal;
#[cfg(test)]
mod tests_gate_comply;
#[cfg(test)]
mod tests_gate_comply_c3;
#[cfg(test)]
mod tests_gate_comply_c4;
#[cfg(test)]
mod tests_gate_comply_c6;
#[cfg(test)]
mod tests_gate_comply_index;
#[cfg(test)]
mod tests_gate_contract;
#[cfg(test)]
mod tests_gate_depends;
#[cfg(test)]
mod tests_gate_drift;
#[cfg(test)]
mod tests_gate_falsifier;
#[cfg(test)]
mod tests_gate_run;
#[cfg(test)]
mod tests_gate_score;
#[cfg(test)]
mod tests_gate_token;
#[cfg(test)]
mod tests_gate_verify;
#[cfg(test)]
mod tests_replay_count;
#[cfg(test)]
mod tests_webhook_http;
#[cfg(test)]
mod tests_webhook_retry;
#[cfg(test)]
mod tests_webhook_server;
#[cfg(test)]
mod tests_webhook_sig;
pub mod toolchain_zip;
pub mod types;
/// forjar#372: what a config may make a ReadOnly verb execute, removed.
pub mod unattended;
pub mod verdict;
pub mod verify;
pub mod watch_daemon;
pub mod webhook_http;
pub mod webhook_server;
pub mod webhook_sig;
pub mod webhook_source;
pub mod yaml_edit;

pub mod do330;
pub mod dogfood;
pub mod ferrocene;
pub mod flight_grade;
mod kani_production_proofs;
mod kani_proofs;
mod kani_proofs_backup_sync;
mod kani_proofs_disk_budget;
mod kani_proofs_nas_archive;
mod kani_proofs_verb_surface;
pub mod mcdc;
pub mod repro_build;
mod scoring_b;
#[cfg(test)]
mod tests_compliance;
#[cfg(test)]
mod tests_kani_proofs;
#[cfg(test)]
mod tests_policy_boundary;
#[cfg(test)]
mod tests_proptest_convergence;
#[cfg(test)]
mod tests_proptest_handlers;
#[cfg(test)]
mod tests_proptest_idempotency;
#[cfg(test)]
mod tests_purifier;
#[cfg(test)]
mod tests_purifier_b;
#[cfg(test)]
mod tests_scoring;
#[cfg(test)]
mod tests_scoring_b;
#[cfg(test)]
mod tests_scoring_doc;
#[cfg(all(test, feature = "encryption"))]
mod tests_secrets;
#[cfg(test)]
mod tests_security_scanner;
#[cfg(all(test, feature = "encryption"))]
mod tests_state_encryption_enc;
#[cfg(test)]
mod tests_watch_daemon;
mod verus_spec;
