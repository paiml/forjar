use super::*;

const ID: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn canonical_path_round_trips_through_locate() {
    let p = canonical(412, ID).expect("path");
    assert_eq!(p, format!("handoff/receipts/412/{ID}.json"));
    assert_eq!(locate(&p), Location::Canonical);
}

#[test]
fn red_a_traversal_or_non_hex_id_has_no_path() {
    for bad in ["../../etc/passwd", "ABCDEF", "", &ID[..39]] {
        assert_eq!(canonical(1, bad), None, "{bad}");
    }
}

#[test]
fn red_receipts_in_tmp_or_a_scratchpad_do_not_count() {
    for p in [
        "/tmp/r.json",
        "tmp/claude-1000/scratchpad/r.json",
        "receipts/1/x.json",
        "handoff/../tmp/r.json",
    ] {
        assert_eq!(locate(p), Location::Outside, "{p}");
    }
}

#[test]
fn green_the_old_format_under_handoff_is_accepted() {
    assert_eq!(
        locate("handoff/flow-011/old-receipt.json"),
        Location::Legacy
    );
    assert_eq!(
        locate(&format!("handoff/receipts/x/{ID}.json")),
        Location::Legacy
    );
}

#[test]
fn the_handoff_boundary_is_one_component_versus_two() {
    // `handoff` alone is not under handoff/; one more component is. Pins `len() > 1` against `>=` and `<`.
    assert_eq!(locate("handoff"), Location::Outside);
    assert_eq!(locate("handoff/x"), Location::Legacy);
    assert_eq!(locate("handoff/x/y"), Location::Legacy);
}

const ID64: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn is_patch_id_takes_40_or_64_lowercase_hex_and_no_other_length() {
    assert!(is_patch_id(ID));
    assert!(is_patch_id(ID64));
    for len in [0, 1, 39, 41, 63, 65] {
        let s = "a".repeat(len);
        assert!(!is_patch_id(&s), "len {len}");
    }
}

#[test]
fn is_patch_id_byte_range_edges_are_exact() {
    // Ends of 0-9 and a-f are accepted; the bytes just outside them (/ : ` g) and uppercase A are not.
    for c in ['0', '9', 'a', 'f'] {
        assert!(is_patch_id(&format!("{}{c}", &ID[..39])), "{c}");
    }
    for c in ['/', ':', '`', 'g', 'A'] {
        assert!(!is_patch_id(&format!("{}{c}", &ID[..39])), "{c}");
    }
}
