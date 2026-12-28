#![allow(unused_imports)]

#[cfg(unix)]
mod dry_run_never_applies;
#[cfg(unix)]
mod falsification_992_timeout_needs_no_kill_binary;
#[cfg(unix)]
mod falsification_apply_refuses_without_provenance;
mod falsification_budget_unreachable;
mod falsification_canary_apply_is_authorized_b;
mod falsification_canary_runs_prehooks;
#[cfg(unix)]
mod falsification_comply_count_bash_parse;
#[cfg(unix)]
mod falsification_comply_count_control_bytes;
mod falsification_disk_budget_b;
#[cfg(unix)]
mod falsification_dogfood_neon_1743;
mod falsification_e09_one_scheduler_b;
mod falsification_plan_file_honours_every_flag;
mod falsification_release_changelog_counts_the_window;
#[cfg(unix)]
mod falsification_release_check_latest_points_at_the_release;
#[cfg(unix)]
mod falsification_release_check_says_what_is_pending;
mod falsification_resealed_plan_cannot_claim_zero;
#[cfg(unix)]
mod falsification_symlink_at_a_managed_path;
#[cfg(unix)]
mod falsification_undo_prune_per_machine;

mod apply_format;
#[path = "../common/budget_harness.rs"]
mod budget_harness;
#[path = "../common/canary_authz.rs"]
mod canary_authz;
#[cfg(unix)]
#[path = "../release_check_fixture/mod.rs"]
mod release_check_fixture;
