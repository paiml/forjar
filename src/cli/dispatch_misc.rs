//! Misc command dispatch — routes remaining simple commands to handlers.

use super::bootstrap_cmd;
use super::check::*;
use super::destroy::*;
use super::diff_cmd::*;
use super::dispatch_tools::dispatch_misc_tools;
use super::fleet_ops::*;
use super::fleet_reporting::*;
use super::history::*;
use super::infra::*;
use super::init::*;
use super::observe::*;
use super::plan::*;
use super::show::*;
use super::undo::*;
use crate::core::error::ForjarError;

/// Dispatch remaining commands not handled by specialized dispatchers.
pub(crate) fn dispatch_misc_cmd(cmd: Commands, verbose: bool) -> Result<(), String> {
    match cmd {
        cmd @ (Commands::History(..)
        | Commands::StateList(..)
        | Commands::StateMv(..)
        | Commands::StateRm(..)
        | Commands::StateReconstruct(..)
        | Commands::Reseal(..)
        | Commands::Anomaly(..)
        | Commands::Trace(..)
        | Commands::StateEncrypt(..)
        | Commands::StateDecrypt(..)
        | Commands::StateRekey(..)) => dispatch_misc_state(cmd),
        cmd @ (Commands::Show(..)
        | Commands::Codegen(..)
        | Commands::Dogfood(..)
        | Commands::Diff(..)
        | Commands::StackDiff(..)
        | Commands::Compare(..)
        | Commands::EnvDiff(..)
        | Commands::Explain(..)
        | Commands::Env(..)
        | Commands::Environments(..)
        | Commands::Promote(..)
        | Commands::Rules(..)
        | Commands::Plugin(..)
        | Commands::Trigger(..)) => dispatch_misc_config(cmd),

        cmd @ (Commands::Rollback(..)
        | Commands::Rolling(..)
        | Commands::Canary(..)
        | Commands::RetryFailed(..)
        | Commands::Audit(..)
        | Commands::PlanCompact(..)
        | Commands::Compliance(..)
        | Commands::Export(..)
        | Commands::Undo(..)
        | Commands::UndoDestroy(..)) => dispatch_misc_fleet(cmd, verbose),
        cmd @ (Commands::Check(..)
        | Commands::Verify(..)
        | Commands::Fmt(..)
        | Commands::Remediate(..)
        | Commands::Lint(..)
        | Commands::Doctor(..)
        | Commands::Mcp(..)
        | Commands::Bench(..)
        | Commands::Watch(..)) => dispatch_misc_tools(cmd, verbose),
        cmd @ (Commands::Import(..)
        | Commands::Suggest(..)
        | Commands::Template(..)
        | Commands::Score(..)
        | Commands::ConfigMerge(..)
        | Commands::Extract(..)
        | Commands::Inventory(..)
        | Commands::Exec(..)
        | Commands::Facts(..)
        | Commands::Output(..)
        | Commands::Policy(..)
        | Commands::PolicyCoverage(..)
        | Commands::PolicyInstall(..)) => super::dispatch_misc_c::dispatch_misc_ops(cmd, verbose),
        Commands::Find(a) => super::find::cmd_find(&a).map_err(ForjarError::into_message),
        Commands::Comply(a) => super::comply::cmd_comply(&a).map_err(ForjarError::into_message),
        Commands::Disk(a) => {
            super::disk_comply::dispatch_disk(&a).map_err(ForjarError::into_message)
        }
        Commands::Surface(a) => super::surface::cmd_surface(&a).map_err(ForjarError::into_message),
        Commands::Observe(a) => {
            super::host_observe::cmd_observe(&a).map_err(ForjarError::into_message)
        }
        Commands::PermissionDeny(a) => {
            super::permission_deny::cmd_permission_deny(&a).map_err(ForjarError::into_message)
        }
        Commands::ShellGrowth(a) => {
            super::shell_growth::cmd_shell_growth(&a).map_err(ForjarError::into_message)
        }
        Commands::Bootstrap(a) => bootstrap_cmd::cmd_bootstrap(
            &a.addr,
            &a.user,
            a.password_stdin,
            a.ssh_key.as_deref(),
            a.hostname.as_deref(),
            a.skip_key_if_working,
        ),
        other => dispatch_misc_core(other, verbose),
    }
}
use super::commands::*;
/// State, history, and observe commands.
fn dispatch_misc_state(cmd: Commands) -> Result<(), String> {
    match cmd {
        Commands::History(HistoryArgs {
            state_dir,
            machine,
            limit,
            json,
            since,
            resource,
        }) => {
            if let Some(ref res) = resource {
                // Dogfood #208: --resource must compose with --machine.
                return super::history_resource::cmd_history_resource(
                    &state_dir,
                    machine.as_deref(),
                    res,
                    limit,
                    json,
                );
            }
            cmd_history(
                &state_dir,
                machine.as_deref(),
                limit,
                json,
                since.as_deref(),
            )
        }
        Commands::StateList(StateListArgs {
            state_dir,
            machine,
            json,
        }) => cmd_state_list(&state_dir, machine.as_deref(), json),
        Commands::StateMv(StateMvArgs {
            old_id,
            new_id,
            state_dir,
            machine,
        }) => cmd_state_mv(&state_dir, &old_id, &new_id, machine.as_deref()),
        Commands::StateRm(StateRmArgs {
            resource_id,
            state_dir,
            machine,
            force,
        }) => cmd_state_rm(&state_dir, &resource_id, machine.as_deref(), force),
        other => dispatch_misc_state_b(other),
    }
}

/// Print a reconstructed lock in the requested format.
fn print_reconstructed(
    state_dir: &std::path::Path,
    machine: &str,
    at: &str,
    json: bool,
) -> Result<(), String> {
    let lock = crate::core::state::reconstruct::reconstruct_at(state_dir, machine, at)?;
    if json {
        let output = serde_json::to_string_pretty(&lock).map_err(|e| format!("JSON error: {e}"))?;
        println!("{output}");
    } else {
        let output = serde_yaml_ng::to_string(&lock).map_err(|e| format!("YAML error: {}", e))?;
        println!("{}", output);
    }
    Ok(())
}

/// State, history, and observe commands — second group.
fn dispatch_misc_state_b(cmd: Commands) -> Result<(), String> {
    match cmd {
        Commands::StateReconstruct(StateReconstructArgs {
            machine,
            at,
            state_dir,
            json,
        }) => print_reconstructed(&state_dir, &machine, &at, json),
        Commands::Reseal(ResealArgs {
            state_dir,
            file,
            all,
            machine,
            dry_run,
        }) => super::reseal::cmd_reseal(&state_dir, file, all, machine, dry_run),
        Commands::Anomaly(AnomalyArgs {
            state_dir,
            machine,
            min_events,
            json,
        }) => cmd_anomaly(&state_dir, machine.as_deref(), min_events, json),
        Commands::Trace(TraceArgs {
            state_dir,
            machine,
            json,
        }) => cmd_trace(&state_dir, machine.as_deref(), json),
        other => dispatch_misc_state_c(other),
    }
}

/// State-encryption commands — third group.
fn dispatch_misc_state_c(cmd: Commands) -> Result<(), String> {
    match cmd {
        Commands::StateEncrypt(StateEncryptArgs {
            state_dir,
            passphrase,
            json,
        }) => {
            let pass = passphrase.unwrap_or_else(|| "forjar-default".into());
            super::state_encrypt::cmd_state_encrypt(&state_dir, &pass, json)
        }
        Commands::StateDecrypt(StateDecryptArgs {
            state_dir,
            passphrase,
            json,
        }) => {
            let pass = passphrase.unwrap_or_else(|| "forjar-default".into());
            super::state_encrypt::cmd_state_decrypt(&state_dir, &pass, json)
        }
        Commands::StateRekey(StateRekeyArgs {
            state_dir,
            old_passphrase,
            new_passphrase,
            json,
        }) => {
            let old_pass = old_passphrase.unwrap_or_else(|| "forjar-default".into());
            let new_pass = new_passphrase.unwrap_or_else(|| "forjar-default".into());
            super::state_encrypt::cmd_state_rekey(&state_dir, &old_pass, &new_pass, json)
        }
        _ => unreachable!(),
    }
}

/// Config, diff, and environment commands.
fn dispatch_misc_config(cmd: Commands) -> Result<(), String> {
    match cmd {
        Commands::Show(ShowArgs {
            file,
            resource,
            json,
        }) => cmd_show(&file, resource.as_deref(), json),
        Commands::Codegen(CodegenArgs {
            file,
            resource,
            phase,
        }) => crate::core::codegen::emit_for_cli(&file, &resource, &phase),
        Commands::Dogfood(DogfoodArgs { json }) => crate::core::dogfood::report(json),
        Commands::Diff(DiffArgs {
            from,
            to,
            machine,
            resource,
            json,
        }) => cmd_diff(&from, &to, machine.as_deref(), resource.as_deref(), json),
        Commands::StackDiff(StackDiffArgs { file1, file2, json }) => {
            super::stack_diff::cmd_stack_diff(&file1, &file2, json)
        }
        Commands::Compare(CompareArgs { file1, file2, json }) => cmd_compare(&file1, &file2, json),
        Commands::EnvDiff(EnvDiffArgs {
            env1,
            env2,
            state_dir,
            json,
        }) => cmd_env_diff(&env1, &env2, &state_dir, json),
        other => dispatch_misc_config_b(other),
    }
}

/// Config, diff, and environment commands — second half of the same group.
fn dispatch_misc_config_b(cmd: Commands) -> Result<(), String> {
    match cmd {
        Commands::Explain(ExplainArgs {
            file,
            resource,
            json,
        }) => cmd_explain(&file, &resource, json),
        Commands::Env(EnvArgs { file, json }) => cmd_env(&file, json),
        Commands::Environments(subcmd) => super::environments::dispatch_environments(subcmd),
        Commands::Promote(args) => {
            super::promote::cmd_promote(&args.file, &args.target, args.yes, args.dry_run, args.json)
        }
        Commands::Rules(subcmd) => super::rules::dispatch_rules(subcmd),
        Commands::Plugin(subcmd) => super::plugin::dispatch_plugin(subcmd),
        Commands::Trigger(TriggerArgs {
            rulebook,
            file,
            payload,
            dry_run,
            json,
        }) => super::trigger::cmd_trigger(&rulebook, &file, &payload, dry_run, json),
        _ => unreachable!(),
    }
}

/// Fleet, deployment, and rollback commands.
fn dispatch_misc_fleet(cmd: Commands, verbose: bool) -> Result<(), String> {
    match cmd {
        Commands::Rollback(RollbackArgs {
            file,
            revision,
            generation,
            machine,
            dry_run,
            yes,
            state_dir,
        }) => {
            if let Some(gen) = generation {
                super::generation::rollback_to_generation(&state_dir, gen, yes)
            } else {
                cmd_rollback(
                    &file,
                    &state_dir,
                    revision,
                    machine.as_deref(),
                    dry_run,
                    verbose,
                )
            }
        }
        Commands::Rolling(RollingArgs {
            file,
            state_dir,
            batch_size,
            params,
            timeout,
        }) => cmd_rolling(&file, &state_dir, batch_size, &params, timeout),
        Commands::Canary(CanaryArgs {
            file,
            state_dir,
            machine,
            auto_proceed,
            params,
            timeout,
        }) => cmd_canary(&file, &state_dir, &machine, auto_proceed, &params, timeout),
        Commands::RetryFailed(RetryFailedArgs {
            file,
            state_dir,
            params,
            timeout,
        }) => cmd_retry_failed(&file, &state_dir, &params, timeout),
        Commands::Audit(AuditArgs {
            state_dir,
            machine,
            limit,
            json,
        }) => cmd_audit(&state_dir, machine.as_deref(), limit, json),
        other => dispatch_misc_fleet_b(other),
    }
}

/// Fleet, deployment, and rollback commands — second half of the same group.
fn dispatch_misc_fleet_b(cmd: Commands) -> Result<(), String> {
    match cmd {
        Commands::PlanCompact(PlanCompactArgs {
            file,
            state_dir,
            machine,
            json,
        }) => cmd_plan_compact(&file, &state_dir, machine.as_deref(), json),
        Commands::Compliance(ComplianceArgs { file, json }) => cmd_compliance(&file, json),
        Commands::Export(ExportArgs {
            state_dir,
            format,
            machine,
            output,
        }) => cmd_export(&state_dir, &format, machine.as_deref(), output.as_deref()),
        Commands::Undo(UndoArgs {
            file,
            state_dir,
            generations,
            machine,
            dry_run,
            resume,
            yes,
        }) => {
            if resume {
                return cmd_undo_resume(&file, &state_dir, machine.as_deref(), dry_run, yes);
            }
            cmd_undo(
                &file,
                &state_dir,
                generations,
                machine.as_deref(),
                dry_run,
                yes,
            )
        }
        Commands::UndoDestroy(UndoDestroyArgs {
            state_dir,
            machine,
            force,
            dry_run,
        }) => cmd_undo_destroy(&state_dir, machine.as_deref(), force, dry_run),
        _ => unreachable!(),
    }
}

/// Core utility commands and sub-command delegates.
fn dispatch_misc_core(cmd: Commands, verbose: bool) -> Result<(), String> {
    match cmd {
        Commands::Migrate(MigrateArgs { file, output }) => cmd_migrate(&file, output.as_deref()),
        Commands::Completion(CompletionArgs { shell }) => cmd_completion(shell),
        Commands::Schema => cmd_schema(),
        Commands::Test(TestArgs {
            file,
            machine,
            resource,
            tag,
            group,
            json,
            sandbox,
            parallel,
            pairs,
            mutations,
        }) => {
            let opts = super::check_test_runners::RunnerOpts::from_args(
                &sandbox, parallel, pairs, mutations,
            );
            cmd_test(
                &file,
                machine.as_deref(),
                resource.as_deref(),
                tag.as_deref(),
                group.as_deref(),
                json,
                verbose,
                &opts,
            )
        }
        Commands::Workspace(sub) => super::dispatch_misc_b::dispatch_workspace(sub),
        Commands::Secrets(sub) => super::secrets::dispatch_secrets(sub),
        Commands::Snapshot(sub) => super::dispatch_misc_b::dispatch_snapshot(sub),
        Commands::Generation(sub) => super::dispatch_misc_b::dispatch_generation(sub),
        other => super::dispatch_analysis::dispatch_analysis_cmd(other),
    }
}
