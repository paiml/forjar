//! PMAT-2582: the name and the version of an import are data, never commands or options.

use super::provider::{all_providers, import_command, validate_import, ImportConfig};
use std::os::unix::fs::PermissionsExt;

/// Names that write the file `ran` when the shell reads them as text of a command.
const HOSTILE: [&str; 6] = [
    "a;touch ran",
    "a$(touch ran)",
    "a`touch ran`",
    "a';touch ran;'",
    "a|touch ran",
    "a&&touch ran",
];

fn configs(reference: &str, version: Option<&str>) -> Vec<ImportConfig> {
    let config = |provider| ImportConfig {
        provider,
        reference: reference.to_string(),
        version: version.map(str::to_string),
        arch: "x86_64".to_string(),
        options: Default::default(),
    };
    all_providers().into_iter().map(config).collect()
}

/// Run the command with stand-ins for the providers: did `ran` appear, and which arguments came.
fn run(config: &ImportConfig) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    for name in "apt-get cargo uv nix docker tofu terraform apr".split(' ') {
        let path = dir.path().join(name);
        std::fs::write(&path, "#!/bin/sh\nprintf '<%s>' \"$@\" >> args\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::var("PATH").unwrap();
    std::process::Command::new("bash")
        .args(["-c", &import_command(config)])
        .current_dir(dir.path())
        .env("PATH", format!("{}:{path}", dir.path().display()))
        .env("STAGING", dir.path())
        .output()
        .unwrap();
    let args = std::fs::read_to_string(dir.path().join("args")).unwrap();
    (dir.path().join("ran").exists(), args)
}

#[test]
fn a_hostile_name_or_version_reaches_the_provider_as_text() {
    for text in HOSTILE {
        for config in configs(text, None) {
            let (ran, args) = run(&config);
            assert!(!ran, "{:?} ran {text}", config.provider);
            let word = args.split(['<', '>']).any(|arg| arg.ends_with(text));
            assert!(word, "{:?} got {args}, not {text}", config.provider);
        }
        for config in configs("name", Some(text)) {
            assert!(!run(&config).0, "{:?} ran {text}", config.provider);
        }
    }
}

#[test]
fn a_name_or_version_like_an_option_is_refused() {
    for config in [configs("-oX=y", None), configs("name", Some("--config=x"))].concat() {
        let errors = validate_import(&config).join("; ");
        assert!(errors.contains("cannot begin with '-'"), "{errors}");
    }
}

#[test]
fn a_control_character_cannot_hide_an_option() {
    for text in ["\n-oX=y", "\u{7}-x", "a\nb"] {
        for config in [configs(text, None), configs("name", Some(text))].concat() {
            let errors = validate_import(&config).join("; ");
            assert!(errors.contains("control characters"), "{text:?}: {errors}");
        }
    }
}

#[test]
fn an_ordinary_name_gets_no_quotes() {
    for name in ["libssl3", "nixpkgs#ripgrep", "ghcr.io/org/app", "./infra"] {
        for config in configs(name, Some("1.0-2+b1")) {
            assert!(!import_command(&config).contains('\''));
        }
    }
}
