//! Binds `contracts/live-board-v1.yaml` to the `#[contract]` macro by emitting the env vars it reads.
//!
//! Only the equation names are needed, so they are read from the text. A YAML crate here
//! would bring in `unsafe-libyaml`, which is unmaintained (RUSTSEC-2024-0449).

use std::path::Path;

/// The names under the top-level `equations:` key: each on its own line, indented by two.
fn equation_names(contract: &str) -> Vec<&str> {
    contract
        .lines()
        .skip_while(|line| line.trim_end() != "equations:")
        .skip(1)
        .take_while(|line| line.is_empty() || line.starts_with([' ', '#']))
        .filter_map(|line| line.strip_prefix("  "))
        .filter(|line| !line.is_empty() && !line.starts_with([' ', '#']))
        .map(|line| {
            line.trim_end()
                .strip_suffix(':')
                .filter(|name| name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                .unwrap_or_else(|| panic!("not a plain equation name: {line}"))
        })
        .collect()
}

fn main() {
    // Read at run time, so a shared target folder reads the contract of this crate.
    println!("cargo:rerun-if-env-changed=CARGO_MANIFEST_DIR");
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let path = Path::new(&dir).join("../../contracts/live-board-v1.yaml");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).expect("contract is readable");
    let names = equation_names(&text);
    assert!(!names.is_empty(), "the contract names no equation");
    // Arms the macro's registry check: a renamed equation becomes a compile error.
    println!("cargo:rustc-env=CONTRACT_BINDING_SOURCE=binding.yaml");
    for name in names {
        let key = format!("CONTRACT_LIVE_BOARD_V1_{}", name.to_uppercase());
        println!("cargo:rustc-env={key}=implemented");
        println!("cargo:rustc-env={key}_PRE_COUNT=0");
        println!("cargo:rustc-env={key}_POST_COUNT=0");
    }
}
