//! Tests: destroy over multi-machine resources (#1466).

use super::destroy::*;
use crate::core::types;
use std::collections::{HashMap, HashSet};

/// One file resource per entry, all on machine `local`.
fn minimal_config(name: &str, resources: Vec<(&str, &str)>) -> types::ForjarConfig {
    let mut yaml = format!(
        "version: \"1.0\"\nname: {name}\nmachines:\n  local:\n    hostname: localhost\n    addr: 127.0.0.1\nresources:\n"
    );
    for (id, content) in resources {
        yaml.push_str(&format!(
            "  {id}:\n    type: file\n    machine: local\n    path: /tmp/{id}\n    content: \"{content}\"\n"
        ));
    }
    serde_yaml_ng::from_str(&yaml).unwrap()
}

/// What each machine's lock held BEFORE this run: `(machine, resource id)` pairs.
fn held(pairs: &[(&str, &str)]) -> HashMap<String, HashSet<String>> {
    let mut held: HashMap<String, HashSet<String>> = HashMap::new();
    for (machine, id) in pairs {
        held.entry(machine.to_string())
            .or_default()
            .insert(id.to_string());
    }
    held
}

#[test]
fn destroy_targets_every_machine_of_a_multi_target() {
    let resource = types::Resource {
        machine: types::MachineTarget::Multiple(vec!["a".into(), "b".into()]),
        ..Default::default()
    };
    assert_eq!(destroy_target_machines(&resource, None), vec!["a", "b"]);
    assert_eq!(destroy_target_machines(&resource, Some("b")), vec!["b"]);
}

#[test]
fn config_without_keeps_resource_destroyed_on_only_some_machines() {
    let mut config = minimal_config("t", vec![("f", "x")]);
    config.resources.get_mut("f").unwrap().machine =
        types::MachineTarget::Multiple(vec!["a".into(), "b".into()]);
    let held = held(&[("a", "f"), ("b", "f")]);
    let mut destroyed = HashMap::new();
    destroyed.insert("a".to_string(), vec!["f".to_string()]);
    // Destroyed on a only: b still holds f, so it stays recorded.
    assert!(config_without(&config, &destroyed, &held, None)
        .resources
        .contains_key("f"));
    destroyed.insert("b".to_string(), vec!["f".to_string()]);
    // Destroyed on every machine it targets: it leaves the recorded config.
    assert!(!config_without(&config, &destroyed, &held, None)
        .resources
        .contains_key("f"));
}

#[test]
fn config_without_narrows_a_partly_destroyed_resource_to_the_machines_it_remains_on() {
    // `destroy -m a` on a resource targeting [a, b]: the generation must
    // stop declaring it on a, or an `undo` to it re-creates it there.
    let mut config = minimal_config("t", vec![("f", "x")]);
    config.resources.get_mut("f").unwrap().machine =
        types::MachineTarget::Multiple(vec!["a".into(), "b".into()]);
    let held = held(&[("a", "f"), ("b", "f")]);
    let mut destroyed = HashMap::new();
    destroyed.insert("a".to_string(), vec!["f".to_string()]);
    let produced = config_without(&config, &destroyed, &held, None);
    let f = produced.resources.get("f").expect("f stays recorded on b");
    assert_eq!(f.machine, types::MachineTarget::Single("b".into()));
    // The config the run started from is not touched.
    assert_eq!(
        config.resources["f"].machine,
        types::MachineTarget::Multiple(vec!["a".into(), "b".into()])
    );
}

#[test]
fn config_without_leaves_resources_outside_the_destroy_untouched() {
    let mut config = minimal_config("t", vec![("f", "x"), ("g", "y")]);
    config.resources.get_mut("f").unwrap().machine =
        types::MachineTarget::Multiple(vec!["a".into(), "b".into()]);
    let held = held(&[("a", "f"), ("b", "f"), ("local", "g")]);
    let mut destroyed = HashMap::new();
    destroyed.insert("a".to_string(), vec!["f".to_string()]);
    let produced = config_without(&config, &destroyed, &held, None);
    assert_eq!(
        produced.resources["g"].machine,
        config.resources["g"].machine
    );
}

/// Writes `machine`'s lock file holding exactly `ids`.
fn write_lock(state_dir: &std::path::Path, machine: &str, ids: &[&str]) {
    let dir = state_dir.join(machine);
    std::fs::create_dir_all(&dir).unwrap();
    let mut yaml = format!(
        "schema: '1'\nmachine: {machine}\nhostname: h\ngenerated_at: t\ngenerator: g\nblake3_version: b\nresources:\n"
    );
    if ids.is_empty() {
        yaml = yaml.replace("resources:\n", "resources: {}\n");
    }
    for id in ids {
        yaml.push_str(&format!(
            "  {id}:\n    type: file\n    status: converged\n    hash: abc123\n"
        ));
    }
    std::fs::write(dir.join("state.lock.yaml"), yaml).unwrap();
}

// forjar#1590 defect 1, end to end through the real cleanup: `destroy -m a`
// then `destroy -m b` over one state dir. Run 1 destroys f on a and cleanup
// deletes a's lock file. Run 2 must not record f on a, because a has no lock
// and was not tried in run 2.
#[test]
fn a_resource_destroyed_on_each_machine_in_two_runs_leaves_the_generation() {
    let mut config = minimal_config("t", vec![("f", "x")]);
    config.resources.get_mut("f").unwrap().machine =
        types::MachineTarget::Multiple(vec!["a".into(), "b".into()]);
    let machines = vec!["a".to_string(), "b".to_string()];
    let sd = tempfile::tempdir().unwrap();
    write_lock(sd.path(), "a", &["f"]);
    write_lock(sd.path(), "b", &["f"]);

    // Run 1: `destroy -m a`. The destroy succeeded on a.
    let held1 = held_before_run(&config, sd.path());
    let mut ok1 = HashMap::new();
    ok1.insert("a".to_string(), vec!["f".to_string()]);
    cleanup_state_files(sd.path(), &machines, Some("a"));
    let after1 = config_without(&config, &ok1, &held1, Some("a"));
    assert_eq!(
        after1.resources["f"].machine,
        types::MachineTarget::Single("b".into()),
        "after run 1, f still lives on b only"
    );
    assert!(!sd.path().join("a").join("state.lock.yaml").exists());

    // Run 2: `destroy -m b`, reading the state run 1 left behind.
    let held2 = held_before_run(&config, sd.path());
    let mut ok2 = HashMap::new();
    ok2.insert("b".to_string(), vec!["f".to_string()]);
    cleanup_state_files(sd.path(), &machines, Some("b"));
    let after2 = config_without(&config, &ok2, &held2, Some("b"));
    assert!(
        !after2.resources.contains_key("f"),
        "f is on no machine after run 2, so the generation must not hold it"
    );
}

// A destroy that failed on a machine whose lock is absent must leave the
// resource there: no readable lock is no proof that the resource is gone.
#[test]
fn a_failed_destroy_on_a_machine_with_no_lock_keeps_the_resource() {
    let mut config = minimal_config("t", vec![("f", "x")]);
    config.resources.get_mut("f").unwrap().machine =
        types::MachineTarget::Multiple(vec!["a".into(), "b".into()]);
    // b's lock was read and holds f; a has no lock file. The destroy failed on
    // both, so nothing is recorded as destroyed.
    let held = held(&[("b", "f")]);
    let destroyed = HashMap::new();
    let produced = config_without(&config, &destroyed, &held, None);
    assert!(
        produced.resources.contains_key("f"),
        "f still exists on a and b, so the generation must keep it"
    );
}

// With no state at all: a machine this run tried that failed keeps its
// resource, a destroyed one loses it, and a machine outside -m with no lock
// file holds nothing, so its resource is dropped.
#[test]
fn absent_state_dir_drops_untried_and_keeps_tried_failed() {
    let mut config = minimal_config("t", vec![("f", "x"), ("g", "y"), ("h", "z")]);
    config.resources.get_mut("g").unwrap().machine = types::MachineTarget::Single("remote".into());
    let held = HashMap::new();
    let mut destroyed = HashMap::new();
    destroyed.insert("local".to_string(), vec!["f".to_string()]);
    let produced = config_without(&config, &destroyed, &held, Some("local"));
    assert!(
        !produced.resources.contains_key("f"),
        "f was destroyed on the tried machine local, so it is dropped"
    );
    assert!(
        !produced.resources.contains_key("g"),
        "g is outside -m with no lock file on remote, so it holds nothing and is dropped"
    );
    assert!(
        produced.resources.contains_key("h"),
        "h on tried machine local failed to destroy, so it stays"
    );
}

// Untried machine (outside -m) with no lock file: dropped, even though the
// tried machine's destroy succeeded.
#[test]
fn untried_machine_with_no_lock_file_drops_the_resource() {
    let mut config = minimal_config("t", vec![("f", "x")]);
    config.resources.get_mut("f").unwrap().machine =
        types::MachineTarget::Multiple(vec!["a".into(), "b".into()]);
    let held = held(&[("b", "f")]);
    let mut destroyed = HashMap::new();
    destroyed.insert("b".to_string(), vec!["f".to_string()]);
    let produced = config_without(&config, &destroyed, &held, Some("b"));
    assert!(
        !produced.resources.contains_key("f"),
        "a has no lock, so it holds nothing; b was destroyed"
    );
}

// Untried machine whose lock cannot be read: assumed to hold the resource, so
// it stays on that machine in the recorded config.
#[test]
fn untried_machine_with_an_unreadable_lock_keeps_the_resource() {
    let mut config = minimal_config("t", vec![("f", "x")]);
    config.resources.get_mut("f").unwrap().machine =
        types::MachineTarget::Multiple(vec!["a".into(), "b".into()]);
    let sd = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(sd.path().join("a")).unwrap();
    std::fs::write(sd.path().join("a").join("state.lock.yaml"), "resources: [").unwrap();
    let held = held_before_run(&config, sd.path());
    let mut destroyed = HashMap::new();
    destroyed.insert("b".to_string(), vec!["f".to_string()]);
    let produced = config_without(&config, &destroyed, &held, Some("b"));
    assert_eq!(
        produced.resources["f"].machine,
        types::MachineTarget::Single("a".into()),
        "a's lock is unreadable, so a is assumed to hold f and keeps it"
    );
}

// A resource may target an undeclared localhost (parser/validation.rs accepts
// it). Outside -m (here `-m local`) it is not tried, so it stays in the
// generation only while localhost's lock holds it.
#[test]
fn undeclared_localhost_outside_m_stays_in_the_generation() {
    let mut config = minimal_config("t", vec![("f", "x"), ("g", "y")]);
    config.resources.get_mut("g").unwrap().machine =
        types::MachineTarget::Single("localhost".into());
    let held = held(&[("local", "f"), ("localhost", "g")]);
    let mut destroyed = HashMap::new();
    destroyed.insert("local".to_string(), vec!["f".to_string()]);
    let produced = config_without(&config, &destroyed, &held, Some("local"));
    assert!(
        !produced.resources.contains_key("f"),
        "f was destroyed on its only machine, so it is dropped"
    );
    assert!(
        produced.resources.contains_key("g"),
        "g on undeclared localhost is outside -m and its lock holds it, so it stays"
    );
}

// A lock that cannot be read (corrupt file) makes held_before_run assume every
// target holds every resource it names, the pre-fix behaviour.
#[test]
fn held_before_run_assumes_every_target_holds_when_a_lock_is_unreadable() {
    let mut config = minimal_config("t", vec![("f", "x")]);
    config.resources.get_mut("f").unwrap().machine =
        types::MachineTarget::Multiple(vec!["local".into(), "localhost".into()]);
    let state_dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(state_dir.path().join("local")).unwrap();
    std::fs::write(
        state_dir.path().join("local").join("state.lock.yaml"),
        "resources: [",
    )
    .unwrap();
    let held = held_before_run(&config, state_dir.path());
    assert!(held["local"].contains("f"), "unreadable local lock: f assumed held");
    assert!(
        held["localhost"].contains("f"),
        "unreadable lock: every target assumed to hold f, undeclared localhost too"
    );
}
