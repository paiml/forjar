//! Tests: Show, explain, compare, template.

#![allow(unused_imports)]
use super::commands::*;
use super::helpers::*;
use super::helpers_state::*;
use super::helpers_time::*;
use super::show::*;
use crate::core::types::ProvenanceEvent;
use crate::core::{codegen, executor, migrate, parser, planner, resolver, secrets, state, types};
use crate::transport;
use crate::tripwire::{anomaly, drift, eventlog, tracer};
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fj365_output_scripts_flag() {
        let cmd = Commands::Apply(ApplyArgs {
            format: None,
            file: PathBuf::from("f.yaml"),
            state_dir: PathBuf::from("state"),
            machine: None,
            resource: None,
            tag: None,
            group: None,
            force: false,
            refresh: false,
            force_tag: None,
            dry_run: false,
            no_tripwire: false,
            params: vec![],
            auto_commit: false,
            timeout: None,
            json: false,
            env_file: None,
            workspace: None,
            check: false,
            report: false,
            lock: Default::default(),
            output: None,
            progress: false,
            timing: false,
            retry: 0,
            yes: false,
            parallel: false,
            resource_timeout: None,
            rollback_on_failure: false,
            max_parallel: None,
            trace: false,
            notify: None,
            subset: None,
            confirm_destructive: false,
            backup: false,
            exclude: vec![],
            sequential: false,
            diff_only: false,
            notify_slack: None,
            cost_limit: None,
            preview: false,
            tag_filter: None,
            output_scripts: Some(PathBuf::from("/tmp/scripts")),
            resume: false,
            confirm: false,
            max_failures: None,
            rate_limit: None,
            labels: vec![],
            plan_file: None,
            notify_email: None,
            skip: None,
            snapshot_before: None,
            concurrency: None,
            webhook_before: None,
            rollback_snapshot: None,
            retry_delay: None,
            tags: vec![],
            log_file: None,
            comment: None,
            only_changed: false,
            pre_script: None,
            dry_run_json: false,
            notify_webhook: None,
            post_script: None,
            approval_required: false,
            canary_percent: None,
            schedule: None,
            env_name: None,
            dry_run_diff: false,
            notify_pagerduty: None,
            batch_size: None,
            notify_teams: None,
            abort_on_drift: false,
            dry_run_summary: false,
            notify_discord: None,
            rollback_on_threshold: None,
            metrics_port: None,
            notify_opsgenie: None,
            circuit_breaker: None,
            require_approval: None,
            notify_datadog: None,
            change_window: None,
            canary_machine: None,
            notify_newrelic: None,
            max_duration: None,
            notify_grafana: None,
            rate_limit_resources: None,
            checkpoint_interval: None,
            notify_victorops: None,
            blue_green: None,
            dry_run_cost: false,
            notify_msteams_adaptive: None,
            progressive: None,
            approval_webhook: None,
            notify_incident: None,
            sign_off: None,
            notify_sns: None,
            telemetry_endpoint: None,
            runbook: None,
            notify_pubsub: None,
            fleet_strategy: None,
            pre_check: None,
            notify_eventbridge: None,
            dry_run_graph: false,
            post_check: None,
            notify_kafka: None,
            max_retries: None,
            rollback_window: None,
            notify_azure_servicebus: None,
            approval_timeout: None,
            pre_flight: None,
            notify_gcp_pubsub_v2: None,
            checkpoint: None,
            post_flight: None,
            notify_rabbitmq: None,
            gate: None,
            notify_nats: None,
            dry_run_verbose: false,
            explain: false,
            notify_mqtt: None,
            confirmation_message: None,
            summary_only: false,
            notify_redis: None,
            notify_amqp: None,
            pre_apply_hook: None,
            resource_filter: None,
            notify_stomp: None,
            post_apply_hook: None,
            dry_run_shell: false,
            notify_zeromq: None,
            canary_resource: None,
            timeout_per_resource: None,
            notify_grpc: None,
            skip_unchanged: false,
            retry_backoff: None,
            notify_sqs: None,
            plan_output_file: None,
            resource_priority: vec![],
            apply_window: None,
            fail_fast_machine: false,
            notify_mattermost: None,
            cooldown: None,
            exclude_machine: None,
            notify_ntfy: None,
            only_machine: None,
            notify_webhook_headers: None,
            notify_log: None,
            notify_exec: None,
            notify_file: None,
            notify_json: false,
            notify_slack_webhook: None,
            notify_telegram: None,
            notify_webhook_v2: None,
            notify_discord_webhook: None,
            notify_teams_webhook: None,
            notify_slack_blocks: None,
            notify_custom_template: None,
            notify_custom_webhook: None,
            notify_custom_headers: None,
            notify_custom_json: None,
            notify_custom_filter: None,
            notify_custom_retry: None,
            notify_custom_transform: None,
            notify_custom_batch: None,
            notify_custom_deduplicate: None,
            notify_custom_throttle: None,
            notify_custom_aggregate: None,
            notify_custom_priority: None,
            notify_custom_routing: None,
            notify_custom_dedup_window: None,
            notify_custom_rate_limit: None,
            notify_custom_backoff: None,
            notify_custom_circuit_breaker: None,
            notify_custom_dead_letter: None,
            notify_custom_escalation: None,
            notify_custom_correlation: None,
            notify_custom_sampling: None,
            notify_custom_digest: None,
            notify_custom_severity_filter: None,
            policy_check: false,
            policy_dir: PathBuf::from("policies"),
            refresh_only: false,
            encrypt_state: false,
            operator: None,
        });
        match cmd {
            Commands::Apply(ApplyArgs { output_scripts, .. }) => {
                assert_eq!(output_scripts, Some(PathBuf::from("/tmp/scripts")));
            }
            _ => panic!("expected Apply"),
        }
    }

    // ── Phase 23: Developer Experience (FJ-370→FJ-377) ──

    #[test]
    fn test_fj371_template_parse() {
        let cmd = Commands::Template(TemplateArgs {
            recipe: PathBuf::from("recipes/dev.yaml"),
            vars: vec!["user=noah".to_string()],
            json: false,
        });
        match cmd {
            Commands::Template(TemplateArgs { recipe, vars, .. }) => {
                assert_eq!(recipe, PathBuf::from("recipes/dev.yaml"));
                assert_eq!(vars, vec!["user=noah".to_string()]);
            }
            _ => panic!("expected Template"),
        }
    }

    // forjar#2011: `explain` resolves `data:` sources before templates, as `show` does.
    fn explain_data_fixture(dir: &Path, content: &str) -> PathBuf {
        let file = dir.join("forjar.yaml");
        let target = dir.join("f");
        let yaml = format!(
            r#"
version: "1.0"
name: explain-data
machines:
  m1:
    hostname: m1
    addr: 127.0.0.1
resources:
  f:
    type: file
    machine: m1
    path: {}
    content: "{}"
data:
  x:
    type: command
    value: "echo hi"
"#,
            target.display(),
            content
        );
        std::fs::write(&file, yaml).unwrap();
        file
    }

    #[test]
    fn test_fj2011_explain_resolves_data_sources() {
        let dir = tempfile::tempdir().unwrap();
        let file = explain_data_fixture(dir.path(), "v={{data.x}}");
        cmd_explain(&file, "f", false).unwrap();
        cmd_explain(&file, "f", true).unwrap();
    }

    #[test]
    fn test_fj2011_explain_without_data_refs_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let file = explain_data_fixture(dir.path(), "plain");
        cmd_explain(&file, "f", false).unwrap();
        cmd_explain(&file, "f", true).unwrap();
    }
}
