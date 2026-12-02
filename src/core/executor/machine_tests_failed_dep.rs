//! #1375: `failed_dependency` returns the first failed dependency in declared
//! `depends_on` order, not in the order the failures happened.

use super::MachineCounters;

fn counters_with_failed(ids: &[&str]) -> MachineCounters {
    let mut c = MachineCounters::new();
    for id in ids {
        c.failed_resources.insert((*id).to_string());
    }
    c
}

#[test]
fn failed_dependency_follows_declared_order() {
    let c = counters_with_failed(&["b", "c"]);
    let deps = vec!["a".to_string(), "c".to_string(), "b".to_string()];
    assert_eq!(c.failed_dependency(&deps), Some("c"));
}

#[test]
fn failed_dependency_none_when_no_dep_failed() {
    let c = counters_with_failed(&["x"]);
    let deps = vec!["a".to_string(), "b".to_string()];
    assert_eq!(c.failed_dependency(&deps), None);
}
