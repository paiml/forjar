//! CLI dispatch — routes commands to handlers.

use super::commands::*;
use super::destroy::*;
use super::dispatch_apply::dispatch_apply_cmd;
use super::dispatch_graph::dispatch_graph_cmd;
use super::dispatch_lock::dispatch_lock_cmd;
use super::dispatch_misc::dispatch_misc_cmd;
use super::dispatch_status::dispatch_status_cmd;
use super::dispatch_store::dispatch_store_cmd;
use super::dispatch_validate::dispatch_validate;
use super::drift::*;
use super::helpers::*;
use super::init::*;
use super::plan::*;
use super::workspace::resolve_state_dir;
use crate::core::error::ForjarError;
use std::sync::atomic::Ordering;

/// Dispatch a CLI command, returning an error that carries its classification.
///
/// This is the boundary `main` exits through: the process exit code is read off
/// the error's VARIANT ([`ForjarError::exit_code`]), never off its prose. See
/// [`crate::core::error`] for why that distinction is the whole point — an I8
/// bashrs rejection wrapped in the words "transport error" used to exit 4 and
/// tell CI to retry a failure that can never succeed.
///
/// [`dispatch`] itself still returns `Result<(), String>`, so every error it
/// produces is classified here by the named, deliberately-temporary fallback
/// [`ForjarError::from_untyped`]. Sites migrate one at a time; the fallback is
/// what remains until the last one has.
///
/// `merge-queue` is typed end to end, so it is routed here, before the
/// `String` boundary that would discard the class it declared.
pub fn dispatch_classified(cmd: Commands, verbose: u8, no_color: bool) -> Result<(), ForjarError> {
    match cmd {
        Commands::MergeQueue(sub) => super::merge_queue::dispatch_merge_queue(sub),
        Commands::Pool(sub) => super::pool::dispatch_pool(sub),
        Commands::Gate(sub) => super::gate::dispatch_gate(sub),
        Commands::Find(args) => super::find::cmd_find(&args),
        Commands::Comply(args) => super::comply::cmd_comply(&args),
        Commands::Disk(sub) => super::disk_comply::dispatch_disk(&sub),
        Commands::Image(ImageArgs {
            sub: Some(ImageCmd::Comply(args)),
            ..
        }) => super::image_comply::cmd_image_comply(&args),
        Commands::Surface(args) => super::surface::cmd_surface(&args),
        Commands::Observe(args) => super::host_observe::cmd_observe(&args),
        Commands::PermissionDeny(args) => super::permission_deny::cmd_permission_deny(&args),
        Commands::ShellGrowth(args) => super::shell_growth::cmd_shell_growth(&args),
        Commands::StoreImport(args) => super::store_import::dispatch_store_import(&args),
        cmd => dispatch(cmd, verbose, no_color).map_err(ForjarError::from_untyped),
    }
}

/// Dispatch a CLI command.
///
/// The router. Its `String` errors are unclassified — prefer
/// [`dispatch_classified`] anywhere an exit code is derived.
pub fn dispatch(cmd: Commands, verbose: u8, no_color: bool) -> Result<(), String> {
    let verbose = verbose > 0;
    NO_COLOR.store(no_color, Ordering::Relaxed);
    let _locks = super::state_writer_lock::hold_for(&cmd).map_err(ForjarError::into_message)?;
    match cmd {
        Commands::Init(InitArgs { path }) => cmd_init(&path),
        Commands::Validate(args) => dispatch_validate(args),
        Commands::Plan(PlanArgs {
            file,
            machine,
            resource,
            tag,
            group,
            state_dir,
            json,
            output_dir,
            env_file,
            workspace,
            no_diff,
            target,
            cost,
            what_if,
            out,
            why,
            refresh,
            offline,
            params,
        }) => {
            let sd = resolve_state_dir(&state_dir, workspace.as_deref());
            cmd_plan_with_pins(
                &file,
                &sd,
                machine.as_deref(),
                resource.as_deref(),
                tag.as_deref(),
                json,
                verbose,
                output_dir.as_deref(),
                env_file.as_deref(),
                workspace.as_deref(),
                no_diff,
                target.as_deref(),
                cost,
                &what_if,
                out.as_deref(),
                why,
                group.as_deref(),
                &params,
                refresh,
                PlanVersionPins::Check { upstream: !offline },
            )
        }
        cmd @ Commands::Apply(..) => dispatch_apply_cmd(cmd, verbose),
        Commands::Make(args) => super::make::cmd_make(&args, verbose),
        Commands::ImportMakefile(args) => super::makefile_cmd::cmd_import_makefile(&args),
        // FJ-2730: the LSP server had 80 passing tests, a complete stdio
        // implementation and NO entry point — `forjar lsp` was an unrecognized
        // subcommand. Found by sweeping every interface.
        Commands::Verb(a) => crate::verb::cli::dispatch_verb(a.cmd),
        Commands::MergeQueue(sub) => {
            super::merge_queue::dispatch_merge_queue(sub).map_err(ForjarError::into_message)
        }
        Commands::Pool(sub) => super::pool::dispatch_pool(sub).map_err(ForjarError::into_message),
        Commands::Gate(sub) => super::gate::dispatch_gate(sub).map_err(ForjarError::into_message),
        Commands::Lsp => super::lsp::cmd_lsp(),
        Commands::Drift(DriftArgs {
            file,
            machine,
            state_dir,
            tripwire,
            alert_cmd,
            auto_remediate,
            dry_run,
            json,
            env_file,
            workspace,
            all_stacks,
            no_task_checks,
            offline,
        }) => {
            let sd = resolve_state_dir(&state_dir, workspace.as_deref());
            let cfg_path = resolve_drift_config_path(file.as_deref(), std::path::Path::new("."));
            cmd_drift_offline(
                cfg_path.as_deref(),
                &sd,
                machine.as_deref(),
                tripwire,
                alert_cmd.as_deref(),
                auto_remediate,
                dry_run,
                json,
                verbose,
                env_file.as_deref(),
                all_stacks,
                no_task_checks,
                offline,
            )
        }
        Commands::Destroy(DestroyArgs {
            file,
            machine,
            yes,
            state_dir,
        }) => cmd_destroy(&file, &state_dir, machine.as_deref(), yes, verbose),
        cmd @ Commands::Status(..) => dispatch_status_cmd(cmd),
        cmd @ Commands::Graph(..) => dispatch_graph_cmd(cmd),
        // Delegate all lock commands
        cmd @ Commands::Lock(..)
        | cmd @ Commands::LockPrune(..)
        | cmd @ Commands::LockInfo(..)
        | cmd @ Commands::LockCompact(..)
        | cmd @ Commands::LockGc(..)
        | cmd @ Commands::LockExport(..)
        | cmd @ Commands::LockVerify(..)
        | cmd @ Commands::LockDiff(..)
        | cmd @ Commands::LockMerge(..)
        | cmd @ Commands::LockRebase(..)
        | cmd @ Commands::LockSign(..)
        | cmd @ Commands::LockVerifySig(..)
        | cmd @ Commands::LockCompactAll(..)
        | cmd @ Commands::LockRotateKeys(..)
        | cmd @ Commands::LockBackup(..)
        | cmd @ Commands::LockVerifyChain(..)
        | cmd @ Commands::LockStats(..)
        | cmd @ Commands::LockAudit(..)
        | cmd @ Commands::LockCompress(..)
        | cmd @ Commands::LockDefrag(..)
        | cmd @ Commands::LockNormalize(..)
        | cmd @ Commands::LockValidate(..)
        | cmd @ Commands::LockArchive(..)
        | cmd @ Commands::LockSnapshot(..)
        | cmd @ Commands::LockRepair(..)
        | cmd @ Commands::LockHistory(..)
        | cmd @ Commands::LockIntegrity(..)
        | cmd @ Commands::LockRehash(..)
        | cmd @ Commands::LockRestore(..)
        | cmd @ Commands::LockVerifySchema(..)
        | cmd @ Commands::LockTag(..)
        | cmd @ Commands::LockMigrate(..) => dispatch_lock_cmd(cmd),
        // Store-related commands (pin, cache, store, archive, convert)
        cmd @ Commands::Pin(..)
        | cmd @ Commands::Cache(..)
        | cmd @ Commands::Store(..)
        | cmd @ Commands::Archive(..)
        | cmd @ Commands::Convert(..)
        | cmd @ Commands::StoreImport(..) => dispatch_store_cmd(cmd),
        // All remaining commands
        cmd => dispatch_misc_cmd(cmd, verbose),
    }
}

/// Resolve `drift -f`: explicit path always wins; omitted `-f` loads
/// `<cwd>/forjar.yaml` only if present (forjar#900).
pub(super) fn resolve_drift_config_path(
    explicit: Option<&std::path::Path>,
    cwd: &std::path::Path,
) -> Option<std::path::PathBuf> {
    explicit.map(std::path::Path::to_path_buf).or_else(|| {
        let default = cwd.join("forjar.yaml");
        default.exists().then_some(default)
    })
}
