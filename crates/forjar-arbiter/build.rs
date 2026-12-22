//! Binds `contracts/live-board-v1.yaml` to the `#[contract]` macro by emitting the env vars it reads.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize)]
struct Contract {
    equations: BTreeMap<String, Equation>,
}

#[derive(Deserialize)]
struct Equation {
    #[serde(default)]
    postconditions: Vec<String>,
}

fn main() {
    // Read at run time, so a shared target folder reads the contract of this crate.
    println!("cargo:rerun-if-env-changed=CARGO_MANIFEST_DIR");
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let path = Path::new(&dir).join("../../contracts/live-board-v1.yaml");
    println!("cargo:rerun-if-changed={}", path.display());
    let text = std::fs::read_to_string(&path).expect("contract is readable");
    let contract: Contract = serde_yaml_ng::from_str(&text).expect("contract parses");
    // Arms the macro's registry check: a renamed equation becomes a compile error.
    println!("cargo:rustc-env=CONTRACT_BINDING_SOURCE=binding.yaml");
    for (name, eq) in &contract.equations {
        let key = format!("CONTRACT_LIVE_BOARD_V1_{}", name.to_uppercase());
        println!("cargo:rustc-env={key}=implemented");
        println!("cargo:rustc-env={key}_PRE_COUNT=0");
        println!(
            "cargo:rustc-env={key}_POST_COUNT={}",
            eq.postconditions.len()
        );
        for (i, c) in eq.postconditions.iter().enumerate() {
            println!("cargo:rustc-env={key}_POST_{i}={c}");
        }
    }
}
