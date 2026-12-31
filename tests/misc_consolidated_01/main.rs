//! Consolidated integration tests (9 binaries -> 1).

#[path = "../../build_git.rs"]
mod build_git;

mod build_binding_watches_root;
mod build_git_nearest_dir;
mod build_git_out_none;
mod doc_cli_parity;
#[cfg(feature = "gpu-container-test")]
mod gpu_container_transport;
mod install_sh_parity;
mod shell_growth_cli;
mod shell_growth_files;
mod shell_growth_repo;
mod test_fj129_force_distinguishability;
