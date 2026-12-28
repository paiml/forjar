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
        if p == f {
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
        if comes_back {
            assert_eq!(found, [a.clone(), f.clone()]);
            assert!(lost.is_empty(), "{lost:?}");
        } else {
            assert_eq!(found, std::slice::from_ref(&a));
            assert_eq!(lost, std::slice::from_ref(&f));
        }
    }
}
