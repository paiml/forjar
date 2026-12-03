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
    assert!(config_without(&config, &destroyed, &held)
        .resources
        .contains_key("f"));
    destroyed.insert("b".to_string(), vec!["f".to_string()]);
    // Destroyed on every machine it targets: it leaves the recorded config.
    assert!(!config_without(&config, &destroyed, &held)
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
    let produced = config_without(&config, &destroyed, &held);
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
    let produced = config_without(&config, &destroyed, &held);
    assert_eq!(
        produced.resources["g"].machine,
        config.resources["g"].machine
    );
}

// forjar#1590 defect 1: `destroy -m a` then `destroy -m b`. The second run
// destroys f on b only, but a's lock already lost f in the first run. a must
// not be recorded as still holding f, so the generation drops f entirely.
#[test]
fn config_without_ignores_a_machine_whose_lock_lost_the_resource_in_an_earlier_run() {
    let mut config = minimal_config("t", vec![("f", "x")]);
    config.resources.get_mut("f").unwrap().machine =
        types::MachineTarget::Multiple(vec!["a".into(), "b".into()]);
    // Before this run: a's lock was read and no longer holds f (the earlier
    // destroy), b still does.
    let mut held = held(&[("b", "f")]);
    held.insert("a".to_string(), HashSet::new());
    let mut destroyed = HashMap::new();
    destroyed.insert("b".to_string(), vec!["f".to_string()]);
    let produced = config_without(&config, &destroyed, &held);
    assert!(
        !produced.resources.contains_key("f"),
        "f is on no machine after this run, so it must not be recorded on a"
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
    let produced = config_without(&config, &destroyed, &held);
    assert!(
        produced.resources.contains_key("f"),
        "f still exists on a and b, so the generation must keep it"
    );
}

// With no state dir at all, every target has no readable lock, so nothing
// that was not destroyed is dropped from the generation.
#[test]
fn absent_state_dir_keeps_everything_not_destroyed() {
    let config = minimal_config("t", vec![("f", "x"), ("g", "y")]);
    let held = HashMap::new();
    let mut destroyed = HashMap::new();
    destroyed.insert("local".to_string(), vec!["f".to_string()]);
    let produced = config_without(&config, &destroyed, &held);
    assert!(
        !produced.resources.contains_key("f"),
        "f was destroyed on its only machine, so it is dropped"
    );
    assert!(
        produced.resources.contains_key("g"),
        "g was not destroyed, so it must stay even with no state dir"
    );
}

// A resource may target an undeclared localhost (parser/validation.rs accepts
// it). Outside -m it is not destroyed, so it stays in the generation even with
// no lock recorded for localhost.
#[test]
fn undeclared_localhost_outside_m_stays_in_the_generation() {
    let mut config = minimal_config("t", vec![("f", "x"), ("g", "y")]);
    config.resources.get_mut("g").unwrap().machine =
        types::MachineTarget::Single("localhost".into());
    let held = held(&[("local", "f")]);
    let mut destroyed = HashMap::new();
    destroyed.insert("local".to_string(), vec!["f".to_string()]);
    let produced = config_without(&config, &destroyed, &held);
    assert!(
        !produced.resources.contains_key("f"),
        "f was destroyed on its only machine, so it is dropped"
    );
    assert!(
        produced.resources.contains_key("g"),
        "g on undeclared localhost was not destroyed, so it stays"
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
