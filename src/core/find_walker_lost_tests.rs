use super::*;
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
        assert_eq!(found, [a, b.clone()], "{of_root}");
        assert_eq!(lost, [b, f], "{of_root}");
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
