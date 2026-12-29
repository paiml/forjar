//! Tests for `forjar store-import` CLI commands.
//!
//! No test here runs a provider. They used to: every `cargo test` tried a real `cargo install`,
//! `uv pip install`, `apt-get install` and `docker create` on the machine it ran on, and passed
//! whatever came of it. Each test now hands in a stand-in and checks what it was asked for.

#[cfg(test)]
mod tests {
    use crate::cli::commands::{Commands, StoreImportArgs};
    use crate::cli::store_import::*;
    use crate::core::store::provider::{ImportConfig, ImportProvider, ImportResult};
    use std::path::Path;

    /// Run the command with a stand-in provider and return what the provider was asked to import.
    fn asked(provider: &str, reference: &str, version: Option<&str>, json: bool) -> ImportConfig {
        let mut seen = None;
        store_import_with(
            provider,
            reference,
            version,
            Path::new("/nonexistent/store"),
            json,
            |config, ctx| {
                assert_eq!(ctx.store_dir, Path::new("/nonexistent/store"));
                seen = Some(config.clone());
                Ok(ImportResult {
                    store_hash: "blake3:00".into(),
                    store_path: "/nonexistent/store/00".into(),
                    file_count: 1,
                    total_size: 1,
                    provider: config.provider,
                    origin_ref: "origin".into(),
                    cli_command: "true".into(),
                })
            },
        )
        .expect("an import that worked is reported");
        seen.expect("the provider was run")
    }

    // ── cmd_store_import ───────────────────────────────────────────

    #[test]
    fn import_asks_the_named_provider_for_the_reference_and_version() {
        let cases = [
            ("apt", "nginx", Some("1.24.0"), ImportProvider::Apt),
            ("cargo", "ripgrep", None, ImportProvider::Cargo),
            ("docker", "ubuntu:24.04", None, ImportProvider::Docker),
            ("nix", "nixpkgs#ripgrep", None, ImportProvider::Nix),
            ("apr", "meta-llama/Llama-3", None, ImportProvider::Apr),
            // aliases
            ("pip", "requests", Some("2.31.0"), ImportProvider::Uv),
            ("opentofu", "./infra/", None, ImportProvider::Tofu),
            ("tf", "./infra/", None, ImportProvider::Terraform),
            // upper and mixed case
            ("APT", "nginx", None, ImportProvider::Apt),
            ("Docker", "ubuntu:24.04", None, ImportProvider::Docker),
        ];
        for (name, reference, version, want) in cases {
            for json in [false, true] {
                let got = asked(name, reference, version, json);
                assert_eq!(got.provider, want, "{name}");
                assert_eq!(got.reference, reference, "{name}");
                assert_eq!(got.version.as_deref(), version, "{name}");
            }
        }
    }

    /// A failed import fails the command, in both formats, and the error says which import and why.
    #[test]
    fn a_failed_import_is_an_error_that_names_the_provider_and_the_cause() {
        for json in [false, true] {
            let e = store_import_with("apt", "nginx", None, Path::new("/x"), json, |_, _| {
                Err("provider import returned exit code 1".into())
            })
            .unwrap_err();
            assert_eq!(
                e.message(),
                "store-import apt nginx failed: provider import returned exit code 1"
            );
        }
    }

    /// The exit code does not depend on words in the name of the package or in what the provider says.
    #[test]
    fn a_failed_import_exits_1_whatever_its_error_says() {
        for name in ["ripgrep", "connection-pool", "transport-core", "partial-borrow"] {
            for cause in ["exit code 7", "SSH", "drift detected", "YAML parse error"] {
                let e = store_import_with("cargo", name, None, Path::new("/x"), true, |_, _| {
                    Err(cause.into())
                })
                .unwrap_err();
                assert_eq!(e.exit_code(), 1, "{name}: {cause}");
            }
        }
    }

    /// A refused argument exits 3 for a bad reference and 1 for an unknown provider, whatever its name.
    #[test]
    fn a_refused_import_has_a_fixed_exit_code() {
        let code = |provider: &str, reference: &str| {
            cmd_store_import(provider, reference, None, Path::new("/x"), false)
                .unwrap_err()
                .exit_code()
        };
        assert_eq!(code("docker", "two words"), 3);
        for provider in ["homebrew", "transport", "partial"] {
            assert_eq!(code(provider, "nginx"), 1, "{provider}");
        }
    }

    /// The way the program takes hands the declared class on; the text of this error says "transport".
    #[test]
    fn the_program_exits_with_the_declared_class() {
        let args = StoreImportArgs {
            provider: "transport".into(),
            reference: "nginx".into(),
            version: None,
            store_dir: "/x".into(),
            json: false,
            list_providers: false,
        };
        let e = crate::cli::dispatch_classified(Commands::StoreImport(args), 0, true).unwrap_err();
        assert!(e.message().contains("transport"), "{e}");
        assert_eq!(e.exit_code(), 1);
    }

    /// The JSON of a failed import says so: it was never a dry run.
    #[test]
    fn the_json_of_a_failed_import_has_status_failed_and_the_cause() {
        let j = failed_import_json("apt", "nginx", "apt-get install nginx", "origin", "exit 1");
        assert_eq!(j["status"], "failed");
        assert_eq!(j["error"], "exit 1");
        assert_eq!(j["command"], "apt-get install nginx");
    }

    #[test]
    fn a_refused_import_never_runs_the_provider() {
        let run = |provider: &str, reference: &str| {
            store_import_with(provider, reference, None, Path::new("/x"), false, |_, _| {
                panic!("the provider was run")
            })
            .unwrap_err()
            .into_message()
        };
        assert!(run("homebrew", "nginx").contains("unknown provider"));
        assert!(run("docker", "two words").contains("docker image name cannot contain spaces"));
    }

    // ── cmd_import_providers ───────────────────────────────────────

    #[test]
    fn list_providers_text() {
        let r = cmd_import_providers(false);
        assert!(r.is_ok());
    }

    #[test]
    fn list_providers_json() {
        let r = cmd_import_providers(true);
        assert!(r.is_ok());
    }
}
