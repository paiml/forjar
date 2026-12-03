//! Tests: destroy over multi-machine resources (#1466).

use super::destroy::*;
use crate::core::types;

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
    let mut destroyed = std::collections::HashMap::new();
    destroyed.insert("a".to_string(), vec!["f".to_string()]);
    // Destroyed on a only: b still holds f, so it stays recorded.
    assert!(config_without(&config, &destroyed).resources.contains_key("f"));
    destroyed.insert("b".to_string(), vec!["f".to_string()]);
    // Destroyed on every machine it targets: it leaves the recorded config.
    assert!(!config_without(&config, &destroyed).resources.contains_key("f"));
}

#[test]
fn config_without_narrows_a_partly_destroyed_resource_to_the_machines_it_remains_on() {
    // `destroy -m a` on a resource targeting [a, b]: the generation must
    // stop declaring it on a, or an `undo` to it re-creates it there.
    let mut config = minimal_config("t", vec![("f", "x")]);
    config.resources.get_mut("f").unwrap().machine =
        types::MachineTarget::Multiple(vec!["a".into(), "b".into()]);
    let mut destroyed = std::collections::HashMap::new();
    destroyed.insert("a".to_string(), vec!["f".to_string()]);
    let produced = config_without(&config, &destroyed);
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
    let mut destroyed = std::collections::HashMap::new();
    destroyed.insert("a".to_string(), vec!["f".to_string()]);
    let produced = config_without(&config, &destroyed);
    assert_eq!(produced.resources["g"].machine, config.resources["g"].machine);
}
