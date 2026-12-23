//! A folder for one test, removed when the test ends.

use std::ffi::OsStr;
use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};

/// The folder of one test. Dropping it removes it, also when the test fails.
pub struct Folder(PathBuf);

impl Folder {
    /// A fresh, empty folder; `name` and the process number make it this test's own.
    // Not every test file that includes this module calls it.
    #[allow(dead_code)]
    pub fn new(name: &str) -> Folder {
        Folder::at(std::env::temp_dir().join(format!("{name}-{}", std::process::id())))
    }

    /// A fresh, empty folder at `dir`, which must be this test's own.
    pub fn at(dir: PathBuf) -> Folder {
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("folder");
        Folder(dir)
    }
}

impl Deref for Folder {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<OsStr> for Folder {
    fn as_ref(&self) -> &OsStr {
        self.0.as_os_str()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
