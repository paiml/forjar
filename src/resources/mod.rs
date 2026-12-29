//! Resource handlers — generate purified shell for each resource type.
//!
//! Each handler produces:
//! 1. A "check" script that reads current state
//! 2. An "apply" script that converges to desired state
//! 3. A "hash" function that computes the BLAKE3 of observable state

pub mod backup_sync;
pub mod bootable_media;
pub mod build;
pub mod cloud_instance;
pub mod cron;
pub mod disk_budget;
pub mod docker;
pub mod ec2_spot_seat;
pub mod file;
mod file_assert;
pub mod github_release;
mod github_release_check;
pub mod gpu;
pub mod lambda_function;
pub mod lambda_url;
pub mod model;
pub mod mount;
pub mod nas_archive;
pub mod network;
pub mod overlay_interface;
pub mod package;
pub mod package_check;
pub mod pepita;
pub mod s3_bucket;
pub mod service;
pub mod service_exec;
pub mod sqs_queue;
pub mod sync_tools;
pub mod task;
#[cfg(test)]
mod tests_service;
#[cfg(test)]
mod tests_service_converge;
#[cfg(test)]
mod tests_service_exec;
#[cfg(test)]
mod tests_task;
#[cfg(test)]
mod tests_task_bash_quote;
#[cfg(test)]
mod tests_task_fj154;
#[cfg(test)]
mod tests_task_health;
#[cfg(test)]
mod tests_task_phony;
#[cfg(test)]
mod tests_task_state_query;
pub mod tmp_reaper;
pub mod user;
pub mod verdict;
pub mod wasm_bundle;

mod network_b;
#[cfg(test)]
mod tests_build;
#[cfg(test)]
mod tests_cron;
#[cfg(test)]
mod tests_cron_b;
#[cfg(test)]
mod tests_cron_exec;
#[cfg(test)]
mod tests_cron_exec_guard;
#[cfg(test)]
mod tests_cron_fj036;
#[cfg(test)]
mod tests_cron_nosudo;
#[cfg(test)]
mod tests_docker;
#[cfg(test)]
mod tests_docker_b;
#[cfg(test)]
mod tests_docker_c;
#[cfg(test)]
mod tests_file;
#[cfg(test)]
mod tests_file_b;
#[cfg(test)]
mod tests_file_content_escape;
#[cfg(test)]
mod tests_file_staging;
#[cfg(test)]
mod tests_github_release_checksum;
#[cfg(test)]
mod tests_github_release_downgrade;
#[cfg(test)]
mod tests_github_release_verified;
#[cfg(test)]
mod tests_gpu;
#[cfg(test)]
mod tests_gpu_rocm;
#[cfg(test)]
mod tests_mount;
#[cfg(test)]
mod tests_mount_b;
#[cfg(test)]
mod tests_mount_fstab;
#[cfg(test)]
mod tests_mount_options;
#[cfg(test)]
mod tests_network_ufw;
#[cfg(test)]
mod tests_package;
#[cfg(test)]
mod tests_package_apt_version;
#[cfg(test)]
mod tests_package_b;
#[cfg(test)]
mod tests_package_c;
#[cfg(test)]
mod tests_package_cargo_pin;
#[cfg(test)]
mod tests_package_d;
#[cfg(test)]
mod tests_package_e;
#[cfg(test)]
mod tests_package_held;
#[cfg(test)]
mod tests_package_minver;
#[cfg(test)]
mod tests_package_uv_pin;
#[cfg(test)]
mod tests_user;
#[cfg(test)]
mod tests_user_authkeys_escape;
#[cfg(test)]
mod tests_user_b;
#[cfg(test)]
mod tests_user_check_attrs;
