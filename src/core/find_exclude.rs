//! Secret-path exclusion for the find walker.
//!
//! The walker asks this matcher before it stats or reads a path, so key
//! material, credential files and dotenv files never enter the index.
//! The matcher is pure: it looks only at the path text.

use std::ffi::OsStr;
use std::path::{Component, Path};

/// Directory names whose whole subtree is excluded (ASCII case-insensitive).
/// Browser profiles are not listed here: a bare name such as `firefox` or
/// `chromium` also matches unrelated source trees, so they are in the pairs.
const SECRET_DIRS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".password-store",
    "sudoers.d",
    ".mozilla",
];

/// Two-component directory paths (`parent/child`) excluded as a subtree.
/// Matched as adjacent components, ASCII case-insensitive.
const SECRET_DIR_PAIRS: &[(&str, &str)] = &[
    (".config", "gcloud"),
    (".config", "gh"),
    (".config", "google-chrome"),
    (".config", "chromium"),
    (".config", "BraveSoftware"),
    ("snap", "chromium"),
    (".docker", "config.json"),
];

/// File names excluded exactly. Lowercase: the file name is lowercased first.
const SECRET_FILES: &[&str] = &[".netrc", ".git-credentials", "shadow", "gshadow", "sudoers"];

/// Name prefixes of SSH private and public key files. Lowercase.
const SECRET_KEY_PREFIXES: &[&str] = &["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];

/// Name prefixes of shadow and gshadow backups, which hold password hashes. Lowercase.
const SECRET_BACKUP_PREFIXES: &[&str] = &["shadow-", "gshadow-"];

/// File extensions that mark key or keystore material. Lowercase.
const SECRET_EXTENSIONS: &[&str] = &["pem", "key", "p12", "pfx", "kdbx"];

/// Lowercase key for one path component. A non-UTF-8 name keeps its ASCII
/// tokens: lossy decoding turns each invalid byte into U+FFFD, every secret
/// token is ASCII, so the leading replacement characters are dropped.
fn component_key(raw: &OsStr) -> String {
    raw.to_string_lossy()
        .trim_start_matches('\u{FFFD}')
        .to_ascii_lowercase()
}

/// Components of `path` with `.` removed and each `..` folded into the
/// component before it, so `a/x/../b` yields `a`, `b`. A leading `..` is kept.
fn normalized_keys(path: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if out
                    .last()
                    .is_some_and(|l| l.as_str() != "/" && l.as_str() != "..")
                {
                    out.pop();
                } else {
                    out.push("..".to_string());
                }
            }
            other => out.push(component_key(other.as_os_str())),
        }
    }
    out
}

/// True when the component keys contain a secret directory or a secret pair.
fn has_secret_dir(parts: &[String]) -> bool {
    parts
        .iter()
        .any(|c| SECRET_DIRS.iter().any(|d| c.eq_ignore_ascii_case(d)))
        || parts.windows(2).any(|w| {
            let (a, b) = (w[0].as_str(), w[1].as_str());
            SECRET_DIR_PAIRS
                .iter()
                .any(|(x, y)| a.eq_ignore_ascii_case(x) && b.eq_ignore_ascii_case(y))
                || (a.eq_ignore_ascii_case(".cargo") && b.starts_with("credentials"))
                || (a.eq_ignore_ascii_case(".claude")
                    && (b.starts_with(".credentials")
                        || b.contains("auth")
                        || b.contains("cred")
                        || b.contains("token")))
        })
}

/// Returns true when `path` must be excluded from the find index.
///
/// A path is excluded when any of its components is a secret directory, or
/// when its file name is secret material (a dotenv file, an SSH key, a
/// shadow or sudoers file, or a key or keystore by extension).
pub fn is_excluded_secret_path(path: &Path) -> bool {
    // Match the raw components and the `..`-folded ones: a `..` can hide a
    // pair from the raw list, and folding can only add a match, never remove one.
    let raw: Vec<String> = path
        .components()
        .map(|c| component_key(c.as_os_str()))
        .collect();
    if has_secret_dir(&raw) || has_secret_dir(&normalized_keys(path)) {
        return true;
    }
    let name = path.file_name().map(component_key).unwrap_or_default();
    if SECRET_FILES.contains(&name.as_str()) {
        return true;
    }
    if name == ".env" || name.starts_with(".env.") {
        return true;
    }
    if SECRET_KEY_PREFIXES.iter().any(|p| name.starts_with(p))
        || SECRET_BACKUP_PREFIXES.iter().any(|p| name.starts_with(p))
        || ["secret", "credential", "token"]
            .iter()
            .any(|w| name.contains(w))
    {
        return true;
    }
    path.extension().is_some_and(|e| {
        let ext = e.to_string_lossy().to_ascii_lowercase();
        SECRET_EXTENSIONS.contains(&ext.as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::is_excluded_secret_path;
    use std::path::Path;

    #[test]
    fn excludes_key_material_and_credentials() {
        let secret = [
            "/home/u/.ssh",
            "/home/u/.ssh/config",
            "/home/u/.ssh/id_ed25519",
            "/root/.gnupg/pubring.kbx",
            "/home/u/.aws/credentials",
            "/home/u/.kube/config",
            "/home/u/.netrc",
            "/home/u/.git-credentials",
            "/srv/app/.env",
            "/srv/app/.env.production",
            "/home/u/id_rsa",
            "/home/u/id_rsa.pub",
            "/etc/shadow",
            "/etc/gshadow",
            "/etc/sudoers",
            "/srv/tls/server.key",
            "/srv/tls/cert.pem",
            "/srv/tls/store.p12",
            "/srv/tls/vault.kdbx",
            "/srv/tls/server.PEM",
            "/srv/tls/store.P12",
            "/srv/tls/vault.KDBX",
            "/srv/app/.ENV",
            "/home/u/ID_RSA",
            "/etc/SHADOW",
            "/etc/shadow-",
            "/etc/gshadow-",
            "/etc/sudoers.d/90-admin",
            "/home/u/.azure/accessTokens.json",
            "/home/u/.password-store/mail/work.gpg",
            "/home/u/.config/gcloud/application_default_credentials.json",
            "/home/u/.config/gcloud/credentials.db",
            "/home/u/.CONFIG/GCloud/legacy_credentials",
        ];
        for p in secret {
            assert!(
                is_excluded_secret_path(Path::new(p)),
                "expected excluded: {p}"
            );
        }
    }

    #[test]
    fn keeps_ordinary_paths() {
        let ordinary = [
            "/etc/hosts",
            "/var/lib/app/data.db",
            "/var/log/syslog",
            "/srv/app/environment.md",
            "/srv/app/.envrc",
            "/srv/app/keyboard.txt",
            "/srv/app/id_check.sh",
            "/home/u/src/ssh-tools/main.rs",
            "/home/u/src/aws-notes/readme.md",
            "/home/u/.config/nvim/init.lua",
            "/home/u/.config/app/settings.toml",
            "/home/u/.config/gcloud-tools/notes.md",
            "/home/u/src/gcloud/main.rs",
            "/home/u/.config",
        ];
        for p in ordinary {
            assert!(!is_excluded_secret_path(Path::new(p)), "expected kept: {p}");
        }
    }

    #[test]
    fn relative_paths_are_matched_by_component() {
        assert!(is_excluded_secret_path(Path::new(
            "project/.ssh/known_hosts"
        )));
        assert!(!is_excluded_secret_path(Path::new("project/ssh")));
    }

    #[test]
    fn keeps_source_paths_named_like_browsers() {
        let ordinary = [
            "/home/u/src/firefox/main.rs",
            "/home/u/src/chromium/README.md",
            "/home/u/src/google-chrome/notes.md",
            "/home/u/src/BraveSoftware/build.rs",
        ];
        for p in ordinary {
            assert!(!is_excluded_secret_path(Path::new(p)), "expected kept: {p}");
        }
    }

    #[test]
    fn excludes_browser_profile_data() {
        let profiles = [
            "/home/u/.mozilla/firefox/x.default/logins.json",
            "/home/u/.config/chromium/Default/Login Data",
            "/home/u/.config/google-chrome/Default/Cookies",
            "/home/u/.config/BraveSoftware/Brave-Browser/Default/Login Data",
            "/home/u/snap/chromium/common/chromium/Default/Login Data",
        ];
        for p in profiles {
            assert!(
                is_excluded_secret_path(Path::new(p)),
                "expected excluded: {p}"
            );
        }
    }

    #[test]
    fn excludes_paths_reached_through_parent_dir() {
        // `..` must not hide the secret directory pair that the resolved path has.
        let secret = [
            "/home/u/.config/x/../gh/hosts.yml",
            "/home/u/.claude/x/../auth.json",
            "/home/u/src/../.ssh/notes",
        ];
        for p in secret {
            assert!(
                is_excluded_secret_path(Path::new(p)),
                "expected excluded: {p}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn excludes_non_utf8_directory_components() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        use std::path::PathBuf;
        // A non-UTF-8 component must still take part in the directory pair rules.
        let mut p = PathBuf::from("/home/u/.claude");
        p.push(OsStr::from_bytes(b"\xffauth.json"));
        assert!(is_excluded_secret_path(&p), "expected excluded: {p:?}");
    }

    #[cfg(unix)]
    #[test]
    fn excludes_non_utf8_key_names() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        use std::path::PathBuf;
        // Invalid UTF-8 in the file name must not skip the name, prefix or
        // extension checks.
        let names: [&[u8]; 4] = [b"\xff.pem", b"\xffid_rsa", b"\xff.env", b"\xff.p12"];
        for raw in names {
            let mut p = PathBuf::from("/srv/tls");
            p.push(OsStr::from_bytes(raw));
            assert!(is_excluded_secret_path(&p), "expected excluded: {p:?}");
        }
    }
}
