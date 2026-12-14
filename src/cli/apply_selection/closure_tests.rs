//! Direct tests for the selection pipeline in `closure.rs`: each helper's
//! contract, asserted on its exact output, and the end-to-end closure rule.

use super::*;

const FIXTURE: &str = "version: \"1.0\"\n\
    name: sel\n\
    machines:\n\
    \x20 local:\n\
    \x20   hostname: localhost\n\
    \x20   addr: 127.0.0.1\n\
    resources:\n\
    \x20 a-file:\n\
    \x20   type: file\n\
    \x20   machine: local\n\
    \x20   path: /tmp/a.txt\n\
    \x20   content: \"a\\n\"\n\
    \x20   tags: [web]\n\
    \x20   resource_group: g1\n\
    \x20   depends_on: [b-file]\n\
    \x20 b-file:\n\
    \x20   type: file\n\
    \x20   machine: local\n\
    \x20   path: /tmp/b.txt\n\
    \x20   content: \"b\\n\"\n\
    \x20   tags: [db]\n";

fn config() -> types::ForjarConfig {
    serde_yaml_ng::from_str(FIXTURE).expect("fixture parses")
}

fn ids(config: &types::ForjarConfig) -> Vec<String> {
    config.resources.keys().cloned().collect()
}

#[test]
fn positive_ids_without_a_positive_selector_is_the_whole_config() {
    let got = positive_ids(&config(), &Selectors::default()).expect("ids");
    assert_eq!(got, vec!["a-file".to_string(), "b-file".to_string()]);
}

#[test]
fn positive_ids_intersects_every_supplied_selector() {
    // Each selector matches something alone; the intersection is what is empty,
    // and the error names the combination rather than blaming one flag.
    let sel = Selectors {
        tag: Some("db"),
        group: Some("g1"),
        ..Default::default()
    };
    let err = positive_ids(&config(), &sel).expect_err("empty intersection");
    assert_eq!(
        err,
        "no resources match the selectors: --tag 'db', --group 'g1'"
    );
    let both = Selectors {
        tag: Some("web"),
        group: Some("g1"),
        ..Default::default()
    };
    assert_eq!(
        positive_ids(&config(), &both).expect("ids"),
        vec!["a-file".to_string()]
    );
}

#[test]
fn describe_positive_names_each_supplied_flag_and_nothing_else() {
    assert_eq!(Selectors::default().describe_positive(), "");
    let sel = Selectors {
        resource: Some("a-file"),
        tag: Some("web"),
        subset: Some("a*"),
        goals: &["all".to_string()],
        // Negative and machine selectors never appear in the positive description.
        skip: Some("b-file"),
        machine: Some("local"),
        ..Default::default()
    };
    assert_eq!(
        sel.describe_positive(),
        "--resource 'a-file', --tag 'web', --subset 'a*', goals [\"all\"]"
    );
}

#[test]
fn has_positive_is_true_only_for_a_positive_selector() {
    assert!(!Selectors::default().has_positive());
    assert!(Selectors {
        resource: Some("x"),
        ..Default::default()
    }
    .has_positive());
    assert!(Selectors {
        resource_filter: Some("x*"),
        ..Default::default()
    }
    .has_positive());
    let goals = ["g".to_string()];
    assert!(Selectors {
        goals: &goals,
        ..Default::default()
    }
    .has_positive());
    // Machine and exclude narrowing do not select resources on their own.
    assert!(!Selectors {
        machine: Some("local"),
        only_machine: Some("local"),
        exclude: Some("x*"),
        skip: Some("a-file"),
        ..Default::default()
    }
    .has_positive());
}

#[test]
fn matches_globs_requires_subset_and_resource_filter_together() {
    let sel = Selectors {
        subset: Some("a*"),
        resource_filter: Some("*-file"),
        ..Default::default()
    };
    assert!(matches_globs("a-file", &sel));
    assert!(!matches_globs("b-file", &sel), "subset a* excludes b-file");
    let only_filter = Selectors {
        resource_filter: Some("c*"),
        ..Default::default()
    };
    assert!(!matches_globs("a-file", &only_filter));
    assert!(matches_globs("a-file", &Selectors::default()));
}

#[test]
fn check_skip_refuses_an_unknown_id_and_lists_the_known_ones_sorted() {
    let cfg = config();
    assert!(check_skip(&cfg, None).is_ok());
    assert!(check_skip(&cfg, Some("a-file")).is_ok());
    assert_eq!(
        check_skip(&cfg, Some("zz")).expect_err("unknown"),
        "--skip 'zz' matches no resource in this config. Known: a-file, b-file"
    );
}

#[test]
fn check_machine_refuses_an_unknown_machine_under_its_own_flag() {
    let cfg = config();
    assert!(check_machine(&cfg, None, "--only-machine").is_ok());
    assert!(check_machine(&cfg, Some("local"), "--only-machine").is_ok());
    assert_eq!(
        check_machine(&cfg, Some("nope"), "--exclude-machine").expect_err("unknown"),
        "--exclude-machine 'nope' matches no machine in this config. Known: local"
    );
}

#[test]
fn check_glob_selectors_names_the_exclude_that_matches_nothing() {
    let cfg = config();
    let ok = Selectors {
        exclude: Some("a-*"),
        ..Default::default()
    };
    assert!(check_glob_selectors(&cfg, &ok).is_ok());
    let bad = Selectors {
        exclude: Some("zz*"),
        ..Default::default()
    };
    assert_eq!(
        check_glob_selectors(&cfg, &bad).expect_err("no match"),
        "--exclude 'zz*' matches no resource in this config. Known: a-file, b-file"
    );
}

#[test]
fn is_resource_negative_is_true_for_exclude_and_skip_only() {
    assert!(is_resource_negative("--exclude 'x*'"));
    assert!(is_resource_negative("--skip 'a-file'"));
    assert!(!is_resource_negative("--only-machine 'local'"));
    assert!(!is_resource_negative("--exclude-machine 'local'"));
}

#[test]
fn empty_after_narrowing_names_each_distinct_cause_once() {
    let dropped = vec![
        ("a-file".to_string(), "--exclude 'x'".to_string()),
        ("b-file".to_string(), "--exclude 'x'".to_string()),
        ("c-file".to_string(), "--skip 'c'".to_string()),
    ];
    assert_eq!(
        empty_after_narrowing(&dropped, 3),
        "no resources remain: --exclude 'x', --skip 'c' removed every selected resource (3 of 3)"
    );
}

#[test]
fn added_suffix_is_empty_until_the_closure_adds_something() {
    let none = Selection::default();
    assert_eq!(added_suffix(&none), "");
    let two = Selection {
        dependencies_added: 2,
        ..Default::default()
    };
    assert_eq!(added_suffix(&two), ", +2 dependencies");
}

#[test]
fn scope_selector_used_is_true_for_each_of_the_four_scope_selectors() {
    assert!(!scope_selector_used(&Selectors::default()));
    let cases = [
        Selectors {
            skip: Some("a-file"),
            ..Default::default()
        },
        Selectors {
            only_machine: Some("local"),
            ..Default::default()
        },
        Selectors {
            exclude_machine: Some("local"),
            ..Default::default()
        },
        Selectors {
            resource_filter: Some("a*"),
            ..Default::default()
        },
    ];
    for sel in cases {
        assert!(scope_selector_used(&sel));
    }
    // The positive and exclude selectors have their own lines; they are not scope selectors.
    assert!(!scope_selector_used(&Selectors {
        resource: Some("a-file"),
        exclude: Some("x*"),
        ..Default::default()
    }));
}

#[test]
fn resolve_selection_closes_a_targeted_resource_over_its_dependencies() {
    // `a-file` depends on `b-file`: a targeted apply must keep the prerequisite
    // (#615), and the selection reports that one dependency was added.
    let mut cfg = config();
    let sel = Selectors {
        resource: Some("a-file"),
        ..Default::default()
    };
    let out = resolve_selection(&mut cfg, &sel, false).expect("selection");
    assert_eq!(out.selected, 1);
    assert_eq!(out.dependencies_added, 1);
    assert_eq!(ids(&cfg), vec!["a-file".to_string(), "b-file".to_string()]);
}

#[test]
fn resolve_selection_with_an_exclude_that_empties_the_selection_is_an_error() {
    let mut cfg = config();
    let excludes = ["*".to_string()];
    let sel = Selectors {
        resource: Some("a-file"),
        excludes: &excludes,
        ..Default::default()
    };
    let err = resolve_selection(&mut cfg, &sel, false).expect_err("nothing left");
    assert!(err.starts_with("no resources remain:"), "{err}");
}
