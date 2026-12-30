//! Unit tests of the judgement: `contracts/shell-growth-v1.yaml`.

use super::*;

fn tree(files: &[(&str, usize)]) -> Tree {
    files
        .iter()
        .map(|(p, n)| (p.as_bytes().to_vec(), *n))
        .collect()
}

fn renames(pairs: &[(&str, &str)]) -> Renames {
    pairs
        .iter()
        .map(|(new, old)| (new.as_bytes().to_vec(), old.as_bytes().to_vec()))
        .collect()
}

#[test]
fn a_new_file_is_refused_even_when_the_total_falls() {
    let r = judge(tree(&[("a.sh", 9)]), tree(&[("b.sh", 1)]), &renames(&[]));
    assert_eq!(r.refused.len(), 1);
    assert_eq!(r.grown(), 0);
    assert!(!r.passes());
}

#[test]
fn a_rename_passes_only_when_it_did_not_grow() {
    let pair = renames(&[("b.sh", "a.sh")]);
    let base = || tree(&[("a.sh", 5), ("c.sh", 5)]);
    assert!(judge(base(), tree(&[("b.sh", 5), ("c.sh", 5)]), &pair).passes());
    let grew = judge(base(), tree(&[("b.sh", 6), ("c.sh", 1)]), &pair);
    assert_eq!(grew.refused[0].from, Some((b"a.sh".to_vec(), 5)));
}

#[test]
fn a_rename_from_a_file_that_was_not_bash_is_a_new_file() {
    let r = judge(
        tree(&[]),
        tree(&[("a.sh", 1)]),
        &renames(&[("a.sh", "a.py")]),
    );
    assert_eq!(r.refused[0].from, None);
}

#[test]
fn growth_of_the_total_is_refused_and_shrinking_passes() {
    let base = || tree(&[("a.sh", 5), ("b.sh", 5)]);
    let up = judge(base(), tree(&[("a.sh", 7), ("b.sh", 4)]), &renames(&[]));
    assert_eq!(up.grown(), 1);
    assert!(!up.passes());
    assert!(judge(base(), tree(&[("a.sh", 6), ("b.sh", 4)]), &renames(&[])).passes());
    assert!(judge(base(), tree(&[]), &renames(&[])).passes());
}

#[test]
fn duplicate_or_copy_renames_are_refused() {
    let dup = renames(&[("b.sh", "a.sh"), ("c.sh", "a.sh")]);
    let r = judge(
        tree(&[("a.sh", 10)]),
        tree(&[("b.sh", 4), ("c.sh", 4)]),
        &dup,
    );
    assert_eq!(r.refused.len(), 1);
    assert!(!r.passes());

    let copy = renames(&[("b.sh", "a.sh")]);
    let r2 = judge(
        tree(&[("a.sh", 10)]),
        tree(&[("a.sh", 5), ("b.sh", 5)]),
        &copy,
    );
    assert_eq!(r2.refused.len(), 1);
    assert!(!r2.passes());
}

#[test]
fn large_line_totals_cannot_mask_growth_via_saturation() {
    let r = judge(
        tree(&[("a.sh", usize::MAX / 2 + 1), ("b.sh", usize::MAX / 2 + 1)]),
        tree(&[("a.sh", usize::MAX), ("b.sh", usize::MAX)]),
        &renames(&[]),
    );
    assert!(r.grown() > 0);
    assert!(!r.passes());
}
