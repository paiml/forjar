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

/// `x` is moved from the folder that is read second into the one that is being read.
#[test]
fn a_folder_moved_into_one_already_read_is_found_there() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    for name in ["a", "b"] {
        std::fs::create_dir_all(root.join(name).join(format!("x{name}/deep"))).unwrap();
        std::fs::write(root.join(name).join("f"), b"x").unwrap();
    }
    let moved = Cell::new(false);
    let skip = |p: &Path| {
        if p.ends_with("a/f") || p.ends_with("b/f") {
            let (here, there) = match p.ends_with("a/f") {
                true => ("a", "xb"),
                false => ("b", "xa"),
            };
            let from = root.join(&there[1..]).join(there);
            if !moved.replace(true) {
                std::fs::rename(from, root.join(here).join("in")).unwrap();
            }
        }
        false
    };
    let (found, lost) = walk(&root, &skip, &|_| {});
    let is_in = |end: &str| found.iter().filter(|p| p.ends_with(end)).count();
    assert_eq!((is_in("in"), is_in("in/deep")), (1, 1), "{found:?}");
    assert_eq!(found.len(), 8, "{found:?}");
    assert!(lost.is_empty(), "{lost:?}");
}

/// The names of the folder were already asked for when `in` came, so only its time shows it.
#[test]
fn a_folder_that_came_while_its_parent_was_read_is_found_and_nothing_twice() {
    let (d, root, a) = tree();
    let side = d.path().join("side");
    std::fs::create_dir_all(side.join("deep")).unwrap();
    let skip = |p: &Path| {
        if p == a.join("f") && side.exists() {
            std::fs::rename(&side, a.join("in")).unwrap();
        }
        false
    };
    let (found, lost) = walk(&root, &skip, &|_| {});
    let (f, new) = (a.join("f"), a.join("in"));
    assert_eq!(found, [a, f, new.clone(), new.join("deep")]);
    assert!(lost.is_empty(), "{lost:?}");
}

#[test]
fn a_folder_moved_in_at_the_end_is_skipped_by_the_same_rules() {
    let (d, root, a) = tree();
    let side = d.path().join("side");
    std::fs::create_dir(&side).unwrap();
    let skip = |p: &Path| {
        if p == a.join("f") && side.exists() {
            std::fs::rename(&side, a.join("in")).unwrap();
        }
        p.ends_with("in")
    };
    let (found, _) = walk(&root, &skip, &|_| {});
    assert_eq!(found, [a.clone(), a.join("f")]);
}

#[test]
fn a_folder_changed_a_moment_ago_is_not_trusted() {
    let (_d, root, _) = tree();
    let fresh = std::fs::metadata(&root).unwrap();
    assert_eq!(stamp(&fresh), None);
}

#[test]
fn an_error_while_a_folder_is_listed_is_named() {
    let (_d, root, a) = tree();
    let mut lost = Vec::new();
    let mut walk = Walk {
        root: &root,
        root_dev: id_of(&std::fs::metadata(&root).unwrap()).unwrap().0,
        skip: &|_| false,
        on_entry: &mut |_| ControlFlow::Continue(()),
        lost: &mut |p, e| lost.push((p.to_path_buf(), e.kind())),
        stack: Vec::new(),
        later: Vec::new(),
        again: false,
        seen: HashSet::new(),
        read: BTreeMap::new(),
    };
    let broken = std::io::ErrorKind::InvalidData;
    let mut items = std::iter::once(Err(broken.into()));
    assert!(walk.children(&a, folder_id(&a), &mut items).is_continue());
    assert_eq!(lost, [(a, broken)]);
}

#[test]
fn a_path_through_a_file_counts_as_gone() {
    let (_d, _root, a) = tree();
    let through = std::fs::symlink_metadata(a.join("f/below")).unwrap_err();
    assert_eq!(through.kind(), std::io::ErrorKind::NotADirectory);
    assert!(gone(&through));
}

#[test]
fn a_file_that_came_back_is_not_taken_for_deleted() {
    let (_d, _root, a) = tree();
    let id = folder_id(&a);
    assert!(!is_deleted_file(&a.join("f"), id));
    assert!(is_deleted_file(&a.join("g"), id));
}
