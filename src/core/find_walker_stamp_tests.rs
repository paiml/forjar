use super::*;
use std::cell::{Cell, RefCell};
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};

fn tick_ctime() {
    std::thread::sleep(std::time::Duration::from_millis(15));
}

fn walk(
    root: &Path,
    skip: &dyn Fn(&Path) -> bool,
    on: &dyn Fn(&Path),
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut found, mut lost) = (Vec::new(), Vec::new());
    let mut entry = |e: WalkEntry| {
        on(&e.path);
        found.push(e.path);
        ControlFlow::Continue(())
    };
    walk_all(root, skip, &mut entry, &mut |p, _| {
        lost.push(p.to_path_buf())
    })
    .unwrap();
    (found, lost)
}

#[test]
fn visit_returns_none_for_a_different_device_and_some_for_the_root_device() {
    let dir = tempfile::tempdir().unwrap();
    let child = dir.path().join("plain.txt");
    std::fs::write(&child, b"x").unwrap();
    let dev = std::fs::symlink_metadata(&child).unwrap().dev();
    let none = |_: &Path| false;
    assert!(visit(&child, &none, dev + 1, None).unwrap().is_none());
    let seen = visit(&child, &none, dev, None).unwrap();
    let (m, kind) = seen.expect("same device is recorded");
    assert_eq!(m.dev(), dev);
    assert_eq!(kind, EntryKind::File);
}

#[test]
fn opaque_store_names_are_opaque_under_any_parent() {
    assert!(is_opaque_store("sccache", None));
    assert!(is_opaque_store("target", Some("project")));
    assert!(is_opaque_store("node_modules", None));
    assert!(is_opaque_store("overlay2", Some("docker")));
    assert!(!is_opaque_store("targets", None));
    assert!(!is_opaque_store("src", Some("project")));
}

#[test]
fn objects_and_registry_are_opaque_only_under_their_owner_dir() {
    assert!(is_opaque_store("objects", Some(".git")));
    assert!(!is_opaque_store("objects", Some("src")));
    assert!(!is_opaque_store("objects", None));
    assert!(is_opaque_store("registry", Some(".cargo")));
    assert!(!is_opaque_store("registry", Some(".git")));
    assert!(!is_opaque_store("registry", None));
}

#[test]
fn ephemeral_file_delete_does_not_mask_later_move_into_same_dir() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let (a, b) = (root.join("a"), root.join("b"));
    for base in [&a, &b] {
        std::fs::create_dir_all(base.join("child")).unwrap();
        std::fs::write(base.join("child/k"), b"k").unwrap();
        std::fs::write(base.join("tmp_ephemeral"), b"t").unwrap();
        std::fs::create_dir_all(base.join("precious")).unwrap();
        std::fs::write(base.join("precious/data"), b"p").unwrap();
    }
    let deleted = Cell::new(false);
    let moved = Cell::new(false);
    // Delete the ephemeral file during the first directory's read_dir, then later (once that
    // directory finished listing and we are inside its child) move the other dir's `precious`
    // into it across a ctime tick.
    let skip = |p: &Path| {
        if !deleted.get() && p.file_name() == Some(std::ffi::OsStr::new("tmp_ephemeral")) {
            let _ = std::fs::remove_file(p);
            deleted.set(true);
        }
        false
    };
    let (_found, lost) = walk(&root, &skip, &|p| {
        if !moved.get() && p == a.join("child/k") {
            tick_ctime();
            std::fs::rename(b.join("precious"), a.join("precious_moved")).unwrap();
            moved.set(true);
        } else if !moved.get() && p == b.join("child/k") {
            tick_ctime();
            std::fs::rename(a.join("precious"), b.join("precious_moved")).unwrap();
            moved.set(true);
        }
    });
    assert!(deleted.get() && moved.get(), "both mutations must fire");
    assert!(
        !lost.is_empty(),
        "move into dir after ephemeral delete must still be reported lost"
    );
}

fn on_done(
    tag: char,
    root: &Path,
    other: &Path,
    first: &Cell<Option<char>>,
    vanished: &Cell<Option<char>>,
) {
    if first.get().is_none() {
        first.set(Some(tag));
        tick_ctime();
        std::fs::rename(other.join("sub"), root.join("sub")).unwrap();
    } else if vanished.get().is_none() {
        tick_ctime();
        std::fs::remove_dir_all(other).unwrap();
        vanished.set(Some(if tag == 'a' { 'b' } else { 'a' }));
    }
}

#[test]
fn unrelated_permission_denied_does_not_mask_move_into_root_or_vanished_sibling() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let (a, b, c) = (root.join("a"), root.join("b"), root.join("c"));
    for base in [&a, &b] {
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("sub/f"), b"s").unwrap();
        std::fs::write(base.join("done"), b"d").unwrap();
    }
    std::fs::create_dir_all(c.join("locked")).unwrap();
    std::fs::write(c.join("locked/f"), b"s").unwrap();
    std::fs::set_permissions(c.join("locked"), PermissionsExt::from_mode(0o000)).unwrap();

    let denied = std::fs::read_dir(c.join("locked")).is_err();
    let first_done = Cell::new(None);
    let vanished = Cell::new(None);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if p == a.join("done") {
            on_done('a', &root, &b, &first_done, &vanished);
        } else if p == b.join("done") {
            on_done('b', &root, &a, &first_done, &vanished);
        }
    });
    std::fs::set_permissions(c.join("locked"), PermissionsExt::from_mode(0o700)).unwrap();
    let gone_dir = if vanished.get() == Some('a') { &a } else { &b };
    assert!(vanished.get().is_some(), "mutations must fire");
    assert!(lost.contains(&root), "root move must be lost: {lost:?}");
    assert!(
        lost.contains(gone_dir),
        "vanished sibling must be lost: {lost:?}"
    );
    if denied {
        assert!(
            lost.contains(&c.join("locked")),
            "permission denied locked dir must be lost: {lost:?}"
        );
    }
}

#[test]
fn ephemeral_file_recreated_in_second_look_does_not_mask_move_into_same_dir() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let (a, b) = (root.join("a"), root.join("b"));
    for base in [&a, &b] {
        std::fs::create_dir_all(base.join("child")).unwrap();
        std::fs::write(base.join("child/k"), b"k").unwrap();
        std::fs::write(base.join("ephemeral"), b"e").unwrap();
        std::fs::create_dir_all(base.join("precious")).unwrap();
        std::fs::write(base.join("precious/data"), b"p").unwrap();
    }
    let deleted_path: RefCell<Option<PathBuf>> = RefCell::new(None);
    let recreated = Cell::new(false);
    let moved = Cell::new(false);
    let skip = |p: &Path| {
        if deleted_path.borrow().is_none()
            && p.file_name() == Some(std::ffi::OsStr::new("ephemeral"))
        {
            let _ = std::fs::remove_file(p);
            *deleted_path.borrow_mut() = Some(p.to_path_buf());
        } else if deleted_path.borrow().as_deref() == Some(p) && !recreated.replace(true) {
            std::fs::write(p, b"recreated").unwrap();
        }
        false
    };
    let (_found, lost) = walk(&root, &skip, &|p| {
        if !moved.get() && p == a.join("child/k") {
            tick_ctime();
            std::fs::rename(b.join("precious"), a.join("precious_moved")).unwrap();
            moved.set(true);
        } else if !moved.get() && p == b.join("child/k") {
            tick_ctime();
            std::fs::rename(a.join("precious"), b.join("precious_moved")).unwrap();
            moved.set(true);
        }
    });
    assert!(
        recreated.get(),
        "ephemeral file must be recreated on second_look"
    );
    assert!(moved.get(), "concurrent move must fire");
    assert!(
        !lost.is_empty(),
        "recreating ephemeral file in second_look must not mask move into same dir"
    );
}

#[test]
fn vanished_descendant_does_not_mask_move_into_root_or_vanished_parent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let (a, b) = (root.join("a"), root.join("b"));
    for base in [&a, &b] {
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("sub/f"), b"s").unwrap();
        std::fs::write(base.join("done"), b"d").unwrap();
    }
    std::fs::create_dir_all(root.join("c/tmp_dir")).unwrap();
    let first_done = Cell::new(None);
    let vanished = Cell::new(None);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if p == root.join("c/tmp_dir") {
            let _ = std::fs::remove_dir_all(p);
        } else if p == a.join("done") {
            on_done('a', &root, &b, &first_done, &vanished);
        } else if p == b.join("done") {
            on_done('b', &root, &a, &first_done, &vanished);
        }
    });
    let gone_dir = if vanished.get() == Some('a') { &a } else { &b };
    assert!(vanished.get().is_some(), "mutations must fire");
    assert!(lost.contains(&root), "root move must be lost: {lost:?}");
    assert!(
        lost.contains(gone_dir),
        "vanished parent must be lost: {lost:?}"
    );
}

#[test]
fn file_delete_during_read_dir_does_not_mask_concurrent_subdir_rename() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/data"), b"d").unwrap();
    std::fs::write(root.join("tmp"), b"t").unwrap();

    let mutated = Cell::new(false);
    let skip = |p: &Path| {
        if p == root.join("tmp") && !mutated.replace(true) {
            tick_ctime();
            let _ = std::fs::remove_file(p);
            if root.join("sub").exists() {
                let _ = std::fs::rename(root.join("sub"), root.join("sub_renamed"));
            }
        }
        false
    };
    let (_found, lost) = walk(&root, &skip, &|_| {});
    assert!(mutated.get(), "concurrent delete + rename must fire");
    assert!(
        !lost.is_empty(),
        "deleting a regular file during read_dir must not mask a concurrent subdir rename"
    );
}

#[test]
fn non_root_dir_swapped_for_symlink_before_pop_is_reported_lost() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let (a, b, ext_copy) = (root.join("a"), root.join("b"), dir.path().join("ext_copy"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(b.join("precious")).unwrap();
    std::fs::write(b.join("precious/data"), b"p").unwrap();
    let swapped = Cell::new(false);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if p == a && !swapped.replace(true) {
            std::fs::rename(&a, &ext_copy).unwrap();
            symlink(&ext_copy, &a).unwrap();
            if b.join("precious").exists() {
                std::fs::rename(b.join("precious"), ext_copy.join("precious")).unwrap();
            }
        }
    });
    assert!(swapped.get(), "symlink swap must have fired");
    assert!(
        lost.contains(&a),
        "symlink-swapped dir must be lost: {lost:?}"
    );
}

#[test]
fn unstatable_child_in_ctime_changed_dir_fails_closed_and_reports_dir() {
    if nix::unistd::Uid::effective().is_root() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let (a, b) = (root.join("a"), root.join("b"));
    for base in [&a, &b] {
        std::fs::create_dir_all(base.join("child")).unwrap();
        std::fs::write(base.join("child/k"), b"k").unwrap();
        std::fs::create_dir_all(base.join("sub")).unwrap();
    }
    let target: RefCell<Option<PathBuf>> = RefCell::new(None);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if target.borrow().is_none() && (p == a.join("child/k") || p == b.join("child/k")) {
            let (dst, src) = if p == a.join("child/k") {
                (&a, &b)
            } else {
                (&b, &a)
            };
            tick_ctime();
            std::fs::rename(src.join("sub"), dst.join("moved_sub")).unwrap();
            // 0o400: readable (`read_dir` succeeds) but unsearchable (`symlink_metadata` gets EACCES).
            std::fs::set_permissions(dst, PermissionsExt::from_mode(0o400)).unwrap();
            *target.borrow_mut() = Some(dst.to_path_buf());
        }
    });
    let dst = target.borrow().clone().expect("mutation must have fired");
    std::fs::set_permissions(&dst, PermissionsExt::from_mode(0o700)).unwrap();
    assert!(
        lost.contains(&dst),
        "ctime-changed dir with unstatable child must fail closed: {lost:?}"
    );
}

#[test]
fn opaque_store_renamed_to_non_opaque_during_walk_is_reported_lost() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let target = root.join("target");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("artifact"), b"a").unwrap();
    std::fs::create_dir_all(root.join("other")).unwrap();
    std::fs::write(root.join("other/f"), b"f").unwrap();

    let promoted = Cell::new(false);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if !promoted.get() && p == root.join("other/f") {
            tick_ctime();
            std::fs::rename(&target, root.join("promoted")).unwrap();
            promoted.set(true);
        }
    });
    assert!(promoted.get(), "opaque rename must have fired");
    assert!(
        lost.contains(&root),
        "renaming opaque store to non-opaque must report root lost: {lost:?}"
    );
}

#[test]
fn swapped_dir_before_pop_does_not_poison_visited_dir_ids_for_moved_original() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let (a, b, ext) = (root.join("a"), root.join("b"), dir.path().join("ext_x"));
    for base in [&a, &b] {
        std::fs::create_dir_all(base.join("child")).unwrap();
        std::fs::write(base.join("child/k"), b"k").unwrap();
    }
    std::fs::create_dir_all(&ext).unwrap();

    let swapped = Cell::new(false);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if !swapped.get() && p == b.join("child/k") {
            tick_ctime();
            std::fs::rename(&a, b.join("hidden_a")).unwrap();
            std::fs::rename(&ext, &a).unwrap();
            swapped.set(true);
        } else if !swapped.get() && p == a.join("child/k") {
            tick_ctime();
            std::fs::rename(&b, a.join("hidden_b")).unwrap();
            std::fs::rename(&ext, &b).unwrap();
            swapped.set(true);
        }
    });
    assert!(swapped.get(), "dir swap must have fired");
    assert!(
        lost.contains(&a) && lost.contains(&b),
        "both swapped dir and destination dir must be reported lost: {lost:?}"
    );
}

#[test]
fn benign_write_next_to_unreadable_subdir_does_not_falsely_report_parent() {
    if nix::unistd::Uid::effective().is_root() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let locked = root.join("locked");
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::create_dir_all(root.join("other")).unwrap();
    std::fs::write(root.join("other/f"), b"f").unwrap();
    std::fs::set_permissions(&locked, PermissionsExt::from_mode(0o000)).unwrap();

    let wrote = Cell::new(false);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if !wrote.get() && p == root.join("other/f") {
            tick_ctime();
            std::fs::write(root.join("benign_file"), b"ok").unwrap();
            wrote.set(true);
        }
    });
    std::fs::set_permissions(&locked, PermissionsExt::from_mode(0o700)).unwrap();
    assert!(wrote.get(), "benign write must have fired");
    assert_eq!(lost, [locked], "parent must not be falsely reported lost");
}

#[test]
fn replacing_unreadable_subdir_with_unvisited_dir_reports_parent_lost() {
    if nix::unistd::Uid::effective().is_root() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let (locked, ext) = (root.join("locked"), dir.path().join("unvisited_dir"));
    std::fs::create_dir_all(&locked).unwrap();
    std::fs::create_dir_all(&ext).unwrap();
    std::fs::write(ext.join("payload"), b"p").unwrap();
    std::fs::set_permissions(&locked, PermissionsExt::from_mode(0o000)).unwrap();

    let replaced = Cell::new(false);
    let mut lost = Vec::new();
    walk_all(
        &root,
        &|_| false,
        &mut |_| ControlFlow::Continue(()),
        &mut |p, _| {
            lost.push(p.to_path_buf());
            if p == locked && !replaced.replace(true) {
                tick_ctime();
                std::fs::set_permissions(&locked, PermissionsExt::from_mode(0o700)).unwrap();
                std::fs::remove_dir(&locked).unwrap();
                std::fs::rename(&ext, &locked).unwrap();
            }
        },
    )
    .unwrap();
    let _ = std::fs::set_permissions(&locked, PermissionsExt::from_mode(0o700));
    assert!(replaced.get(), "replacement must have fired");
    assert!(
        lost.contains(&root),
        "replacing unreadable subdir with unvisited dir must report parent lost: {lost:?}"
    );
}

#[test]
fn opaque_store_renamed_to_another_opaque_name_is_reported_lost() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let target = root.join("target");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("artifact"), b"a").unwrap();
    std::fs::create_dir_all(root.join("other")).unwrap();
    std::fs::write(root.join("other/f"), b"f").unwrap();

    let renamed = Cell::new(false);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if !renamed.get() && p == root.join("other/f") {
            tick_ctime();
            std::fs::rename(&target, root.join("node_modules")).unwrap();
            renamed.set(true);
        }
    });
    assert!(renamed.get(), "opaque-to-opaque rename must have fired");
    assert!(
        lost.contains(&root),
        "renaming opaque store to another opaque name must report root lost: {lost:?}"
    );
}
