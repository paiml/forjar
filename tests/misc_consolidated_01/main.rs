//! Consolidated integration tests (8 binaries -> 1).

#[path = "../../build_git.rs"]
mod build_git;

mod build_binding_watches_root;
mod build_git_nearest_dir;
mod build_git_out_none;
mod doc_cli_parity;
mod dogfood_p4_cli;
#[cfg(feature = "gpu-container-test")]
mod gpu_container_transport;
mod install_sh_parity;
mod test_fj129_force_distinguishability;
