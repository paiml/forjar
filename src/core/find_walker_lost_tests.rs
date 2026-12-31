use super::*;
use nix::libc;
use std::cell::Cell;

/// `root/a/f`.
fn tree() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let a = root.join("a");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::write(a.join("f"), b"x").unwrap();
    (dir, root, a)
}

/// The names the walk hands out and the paths it says it lost.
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
fn a_folder_renamed_before_it_is_opened_is_counted() {
    let (d, root, a) = tree();
    let away = d.path().join("away");
    let (found, lost) = walk(&root, &|_| false, &|p| {
        if p == a {
            std::fs::rename(&a, &away).unwrap();
        }
    });
    assert_eq!(found, std::slice::from_ref(&a));
    assert_eq!(lost, [a]);
}

#[test]
fn a_folder_that_is_back_at_the_end_is_walked_then() {
    for before_its_stat in [false, true] {
        let (d, root, a) = tree();
        let away = d.path().join("away");
        let asked = Cell::new(0);
        // `skip` is asked first each time `a` is looked at.
        let skip = |p: &Path| {
            if p == a {
                asked.set(asked.get() + 1);
                match asked.get() {
                    1 if before_its_stat => std::fs::rename(&a, &away).unwrap(),
                    2 => std::fs::rename(&away, &a).unwrap(),
                    _ => {}
                }
            }
            false
        };
        let (found, lost) = walk(&root, &skip, &|p| {
            if p == a && !before_its_stat && asked.get() == 1 {
                std::fs::rename(&a, &away).unwrap();
            }
        });
        assert_eq!(found, [a.clone(), a.join("f")], "{before_its_stat}");
        assert!(lost.is_empty(), "{lost:?}");
    }
}

#[test]
fn a_file_that_went_away_is_not_counted() {
    let (_d, root, a) = tree();
    let f = a.join("f");
    let skip = |p: &Path| {
        if p == f && f.exists() {
            std::fs::remove_file(&f).unwrap();
        }
        false
    };
    let (found, lost) = walk(&root, &skip, &|_| {});
    assert_eq!(found, std::slice::from_ref(&a));
    assert!(lost.is_empty(), "{lost:?}");
}

#[test]
fn a_folder_that_cannot_be_opened_is_counted() {
    let (d, root, a) = tree();
    let away = d.path().join("away");
    // Between its entry and its opening `a` becomes a link to itself, which nobody can open.
    let (found, lost) = walk(&root, &|_| false, &|p| {
        if p == a {
            std::fs::rename(&a, &away).unwrap();
            std::os::unix::fs::symlink(&a, &a).unwrap();
        }
    });
    assert_eq!(found, std::slice::from_ref(&a));
    assert_eq!(lost, [a]);
}

#[test]
fn a_folder_that_goes_away_again_at_the_second_look_is_counted() {
    let (d, root, a) = tree();
    let away = d.path().join("away");
    let asked = Cell::new(0);
    let skip = |p: &Path| {
        if p == a {
            asked.set(asked.get() + 1);
            match asked.get() {
                1 => std::fs::rename(&a, &away).unwrap(),
                2 => std::fs::rename(&away, &a).unwrap(),
                _ => {}
            }
        }
        false
    };
    // Its entry is handed out at the second look, and then it is gone before it is opened.
    let (found, lost) = walk(&root, &skip, &|p| {
        if p == a {
            std::fs::rename(&a, &away).unwrap();
        }
    });
    assert_eq!(found, std::slice::from_ref(&a));
    assert_eq!(lost, [a]);
}

#[test]
fn a_file_in_a_folder_renamed_while_it_is_read_is_found_or_named() {
    for comes_back in [true, false] {
        let (d, root, a) = tree();
        let (away, f) = (d.path().join("away"), a.join("f"));
        let asked = Cell::new(0);
        // `a` is open when `f` is looked at for the first time.
        let skip = |p: &Path| {
            if p == f {
                asked.set(asked.get() + 1);
                match asked.get() {
                    1 => std::fs::rename(&a, &away).unwrap(),
                    2 if comes_back => std::fs::rename(&away, &a).unwrap(),
                    _ => {}
                }
            }
            false
        };
        let (found, lost) = walk(&root, &skip, &|_| {});
        // `a` was away when its reading ended, so it is named in both cases.
        if comes_back {
            assert_eq!(found, [a.clone(), f]);
            assert_eq!(lost, [a]);
        } else {
            assert_eq!(found, std::slice::from_ref(&a));
            assert_eq!(lost, [a, f]);
        }
    }
}

#[test]
fn a_file_of_a_folder_replaced_while_it_is_read_is_named() {
    let (d, root, a) = tree();
    let (away, f) = (d.path().join("away"), a.join("f"));
    // The new `a` has no `f`; the old one still does.
    let skip = |p: &Path| {
        if p == f && !away.exists() {
            std::fs::rename(&a, &away).unwrap();
            std::fs::create_dir(&a).unwrap();
        }
        false
    };
    let (found, lost) = walk(&root, &skip, &|_| {});
    assert_eq!(found, std::slice::from_ref(&a));
    assert_eq!(lost, [a, f]);
}

#[test]
fn a_file_is_named_when_a_folder_above_or_the_root_is_renamed() {
    for of_root in [false, true] {
        let (d, root, a) = tree();
        let b = a.join("b");
        std::fs::remove_file(a.join("f")).unwrap();
        std::fs::create_dir(&b).unwrap();
        let (away, f) = (d.path().join("away"), b.join("f"));
        std::fs::write(&f, b"x").unwrap();
        let moved = if of_root { root.clone() } else { a.clone() };
        let skip = |p: &Path| {
            if p == f && !away.exists() {
                std::fs::rename(&moved, &away).unwrap();
            }
            false
        };
        let (found, lost) = walk(&root, &skip, &|_| {});
        assert_eq!(found, [a.clone(), b.clone()], "{of_root}");
        if of_root {
            assert_eq!(lost, [b, f, root, a], "{of_root}");
        } else {
            assert_eq!(lost, [b, f, a], "{of_root}");
        }
    }
}

#[test]
fn a_listed_folder_whose_name_a_file_took_is_named() {
    let (d, root, a) = tree();
    let away = d.path().join("away");
    let (found, lost) = walk(&root, &|_| false, &|p| {
        if p == a {
            std::fs::rename(&a, &away).unwrap();
            std::fs::write(&a, b"x").unwrap();
        }
    });
    assert_eq!(found, std::slice::from_ref(&a));
    assert_eq!(lost, [a]);
}

#[test]
fn a_listed_folder_replaced_before_it_is_read_is_named() {
    for by_a_link in [false, true] {
        let (d, root, a) = tree();
        let (away, other) = (d.path().join("away"), d.path().join("other"));
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("g"), b"x").unwrap();
        let (found, lost) = walk(&root, &|_| false, &|p| {
            if p == a {
                std::fs::rename(&a, &away).unwrap();
                if by_a_link {
                    std::os::unix::fs::symlink(&other, &a).unwrap();
                } else {
                    std::fs::rename(&other, &a).unwrap();
                }
            }
        });
        // The new folder is read at the end; a link is not followed.
        if by_a_link {
            assert_eq!(found, std::slice::from_ref(&a));
        } else {
            assert_eq!(found, [a.clone(), a.join("g")]);
        }
        assert_eq!(lost, [a], "{by_a_link}");
    }
}

#[test]
fn a_folder_swapped_for_a_link_while_it_is_read_is_named() {
    let (d, root, a) = tree();
    let (away, other, f) = (d.path().join("away"), d.path().join("other"), a.join("f"));
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("f"), b"another").unwrap();
    // The path of `f` leads to another file from here on, and nothing fails.
    let skip = |p: &Path| {
        if p == f && !away.exists() {
            std::fs::rename(&a, &away).unwrap();
            std::os::unix::fs::symlink(&other, &a).unwrap();
        }
        false
    };
    let (_, lost) = walk(&root, &skip, &|_| {});
    assert_eq!(lost, [a]);
}

#[test]
fn a_folder_that_was_deleted_before_its_entry_is_named() {
    let (_d, root, a) = tree();
    let skip = |p: &Path| {
        if p == a && a.exists() {
            std::fs::remove_dir_all(&a).unwrap();
        }
        false
    };
    let (found, lost) = walk(&root, &skip, &|_| {});
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(lost, [a]);
}

fn tick_ctime() {
    std::thread::sleep(std::time::Duration::from_millis(15));
}

#[test]
fn folder_moved_from_unread_into_already_read_folder_is_reported_lost() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let (a, b) = (root.join("a"), root.join("b"));
    for (base, tag) in [(&a, "p_a"), (&b, "p_b")] {
        std::fs::create_dir_all(base.join("child")).unwrap();
        std::fs::write(base.join("child/k"), b"k").unwrap();
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("sub").join(tag), b"x").unwrap();
    }
    let moved = Cell::new(false);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if !moved.get() && p == a.join("child/k") {
            tick_ctime();
            std::fs::rename(b.join("sub"), a.join("moved_sub")).unwrap();
            moved.set(true);
        } else if !moved.get() && p == b.join("child/k") {
            tick_ctime();
            std::fs::rename(a.join("sub"), b.join("moved_sub")).unwrap();
            moved.set(true);
        }
    });
    assert!(moved.get(), "concurrent move must have fired");
    assert!(!lost.is_empty(), "moved folder must be reported to lost");
}

#[test]
fn folder_renamed_in_parent_during_listing_is_reported_lost() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/data"), b"x").unwrap();
    std::fs::write(root.join("anchor"), b"a").unwrap();

    // Rename `sub` on the very first entry yielded in `root`, regardless of `read_dir` order.
    let renamed = Cell::new(false);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if p.parent() == Some(root.as_path()) && !renamed.replace(true) {
            tick_ctime();
            std::fs::rename(root.join("sub"), root.join("sub_renamed")).unwrap();
        }
    });
    assert!(renamed.get(), "concurrent rename must have fired");
    assert!(
        !lost.is_empty(),
        "renamed folder parent must be reported lost"
    );
}

#[test]
fn folder_moved_onto_already_read_dir_path_is_reported_lost() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let (a, b) = (root.join("a"), root.join("b"));
    for base in [&a, &b] {
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("sub/leaf"), b"x").unwrap();
    }
    let done = Cell::new(false);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if !done.get() && p == a.join("sub/leaf") {
            tick_ctime();
            std::fs::remove_dir_all(&a).unwrap();
            std::fs::rename(b.join("sub"), &a).unwrap();
            done.set(true);
        } else if !done.get() && p == b.join("sub/leaf") {
            tick_ctime();
            std::fs::remove_dir_all(&b).unwrap();
            std::fs::rename(a.join("sub"), &b).unwrap();
            done.set(true);
        }
    });
    assert!(done.get(), "dir-path replacement move must have fired");
    assert!(
        !lost.is_empty(),
        "folder moved onto already-read dir path must be reported to lost"
    );
}

#[test]
fn folder_moved_onto_already_seen_file_path_is_reported_lost() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let (a, b) = (root.join("a"), root.join("b"));
    for base in [&a, &b] {
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("sub/leaf"), b"x").unwrap();
        std::fs::write(base.join("x"), b"file").unwrap();
    }
    let done = Cell::new(false);
    let (_found, lost) = walk(&root, &|_| false, &|p| {
        if !done.get() && p == a.join("sub/leaf") {
            tick_ctime();
            std::fs::remove_file(a.join("x")).unwrap();
            std::fs::rename(b.join("sub"), a.join("x")).unwrap();
            done.set(true);
        } else if !done.get() && p == b.join("sub/leaf") {
            tick_ctime();
            std::fs::remove_file(b.join("x")).unwrap();
            std::fs::rename(a.join("sub"), b.join("x")).unwrap();
            done.set(true);
        }
    });
    assert!(done.get(), "file-path replacement move must have fired");
    assert!(
        !lost.is_empty(),
        "folder moved onto already-seen file path must be reported to lost"
    );
}

#[test]
fn deleted_file_is_asked_for_once_more_at_end_of_walk() {
    let (_d, root, a) = tree();
    let f = a.join("f");
    let asked = Cell::new(0);
    let skip = |p: &Path| {
        if p == f {
            asked.set(asked.get() + 1);
            match asked.get() {
                1 => std::fs::remove_file(&f).unwrap(),
                2 => std::fs::write(&f, b"recreated").unwrap(),
                _ => {}
            }
        }
        false
    };
    let (found, lost) = walk(&root, &skip, &|_| {});
    assert_eq!(asked.get(), 2, "deleted file must be checked once more");
    assert_eq!(found, [a, f]);
    assert!(lost.is_empty(), "{lost:?}");
}

#[test]
fn read_dir_item_error_is_reported_to_lost() {
    let (_d, root, a) = tree();
    let mut lost_paths = Vec::new();
    let skip = |_: &Path| false;
    let mut on_entry = |_: WalkEntry| ControlFlow::Continue(());
    let mut on_lost = |p: &Path, e: std::io::Error| {
        lost_paths.push((p.to_path_buf(), e.raw_os_error()));
    };
    let mut walk = Walk {
        root: &root,
        root_dev: 0,
        skip: &skip,
        on_entry: &mut on_entry,
        lost: &mut on_lost,
        stack: Vec::new(),
        later: Vec::new(),
        visited: Vec::new(),
        visited_dir_ids: HashSet::new(),
        opaque_dir_ids: HashSet::new(),
        failed_dir_ids: HashMap::new(),
        reported_lost: HashSet::new(),
        again: false,
    };
    let io_err = std::io::Error::from_raw_os_error(libc::EIO);
    let flow = walk.visit_entry(&a, None, Err(io_err));
    assert!(flow.is_continue());
    assert_eq!(lost_paths, [(a, Some(libc::EIO))]);
}

#[test]
fn enotdir_counts_as_gone_and_is_retried_then_named_lost() {
    let enotdir = std::io::Error::from_raw_os_error(libc::ENOTDIR);
    assert!(gone(&enotdir), "ENOTDIR must count as gone");

    let (d, root, a) = tree();
    let (away, f) = (d.path().join("away"), a.join("f"));
    let asked = Cell::new(0);
    // Replace `a` with a regular file before `f` is stat'd -> `symlink_metadata(a/f)` gets ENOTDIR.
    let skip = |p: &Path| {
        if p == f {
            asked.set(asked.get() + 1);
            if asked.get() == 1 {
                std::fs::rename(&a, &away).unwrap();
                std::fs::write(&a, b"now a file").unwrap();
            }
        }
        false
    };
    let (_found, lost) = walk(&root, &skip, &|_| {});
    assert_eq!(
        asked.get(),
        2,
        "ENOTDIR entry must be retried at second look"
    );
    assert!(lost.contains(&f), "{lost:?}");
}
