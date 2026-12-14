//! Secret-path exclusion for the find walker.
//!
//! The walker asks this matcher before it stats or reads a path, so key
//! material, credential files and dotenv files never enter the index.
//! The matcher is pure: it looks only at the path text.

use std::path::Path;

/// Directory names whose whole subtree is excluded (ASCII case-insensitive).
const SECRET_DIRS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".password-store",
    "sudoers.d",
    ".mozilla",
    "google-chrome",
    "chromium",
    "BraveSoftware",
    "firefox",
];

/// Adjacent component sequences excluded as a subtree (ASCII case-insensitive).
const SECRET_DIR_SEQS: &[&[&str]] = &[
    &[".config", "gcloud"],
    &[".config", "gh"],
    &[".docker", "config.json"],
];

/// File names excluded exactly. Lowercase: the file name is lowercased first.
const SECRET_FILES: &[&str] = &[".netrc", ".git-credentials", "shadow", "gshadow", "sudoers"];

/// Name prefixes of SSH private and public key files. Lowercase.
const SECRET_KEY_PREFIXES: &[&str] = &["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];

/// Name prefixes of shadow and gshadow backups, which hold password hashes. Lowercase.
const SECRET_BACKUP_PREFIXES: &[&str] = &["shadow-", "gshadow-"];

/// File extensions that mark key or keystore material. Lowercase.
const SECRET_EXTENSIONS: &[&str] = &["pem", "key", "p12", "pfx", "kdbx"];

/// Returns true when `path` must be excluded from the find index.
///
/// A path is excluded when any of its components is a secret directory, when
/// it sits under a secret directory sequence, or when its file name is secret
/// material (a dotenv file, an SSH key, a shadow or sudoers file, or a key or
/// keystore by extension).
pub fn is_excluded_secret_path(path: &Path) -> bool {
    // Lossy decoding keeps every component, so a non-UTF-8 sibling of a secret
    // name (`.claude/auth\xff.json`) still meets the credential rules. A lossy
    // component never equals an ASCII secret token, so no false match appears.
    let parts: Vec<std::borrow::Cow<'_, str>> = path
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect();
    let in_secret_dir = parts
        .iter()
        .any(|c| SECRET_DIRS.iter().any(|d| c.eq_ignore_ascii_case(d)));
    let in_secret_seq = SECRET_DIR_SEQS
        .iter()
        .any(|seq| parts.windows(seq.len()).any(|w| seq_matches(seq, w)));
    let in_credential_pair = parts.windows(2).any(|w| credential_pair(&w[0], &w[1]));
    if in_secret_dir || in_secret_seq || in_credential_pair {
        return true;
    }
    // A trailing `..` or `.` names no file, so the name and extension come
    // from the last normal component instead of `Path::file_name`.
    let last = last_normal_component(path);
    // A non-UTF-8 name must still reach the checks below. Lossy decoding turns
    // each invalid byte into U+FFFD; every secret token is ASCII, so dropping
    // the leading replacement characters leaves `.pem`, `id_rsa`, `.env`, etc.
    // Lowercasing makes every name and extension check ASCII case-insensitive.
    let lossy = last
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = lossy.trim_start_matches('\u{FFFD}').to_ascii_lowercase();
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
    last.and_then(|n| Path::new(n).extension())
        .is_some_and(|e| {
            let ext = e.to_string_lossy().to_ascii_lowercase();
            SECRET_EXTENSIONS.contains(&ext.as_str())
        })
}

/// The last `Normal` component of `path`, skipping a trailing `..` or `.`.
fn last_normal_component(path: &Path) -> Option<&std::ffi::OsStr> {
    path.components().rev().find_map(|c| match c {
        std::path::Component::Normal(n) => Some(n),
        _ => None,
    })
}

/// True when the adjacent components `window` match the secret sequence `seq`.
/// ASCII case-insensitive.
fn seq_matches(seq: &[&str], window: &[std::borrow::Cow<'_, str>]) -> bool {
    seq.iter()
        .zip(window)
        .all(|(s, c)| c.eq_ignore_ascii_case(s))
}

/// True when two adjacent components form a credential-file parent rule.
/// Matched ASCII case-insensitively.
fn credential_pair(a: &str, b: &str) -> bool {
    let bl = b.to_ascii_lowercase();
    (a.eq_ignore_ascii_case(".cargo") && bl.starts_with("credentials"))
        || (a.eq_ignore_ascii_case(".claude")
            && (bl.starts_with(".credentials")
                || bl.contains("auth")
                || bl.contains("cred")
                || bl.contains("token")))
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
            "/home/u/.config/google-chrome/Default/Login Data",
            "/home/u/.config/chromium/Default/Cookies",
            "/home/u/.var/app/com.google.Chrome/config/google-chrome/Default/Cookies",
            "/home/u/snap/chromium/3000/.config/chromium/Default/Login Data",
            "/home/u/.config/BraveSoftware/Brave-Browser/Default/Login Data",
            "/home/u/.mozilla/firefox/abc.default/key4.db",
            "/home/u/.mozilla/firefox/abc.default/logins.json",
            "/home/u/Library/Application Support/Firefox/Profiles/x.default/cookies.sqlite",
            "/home/u/Library/Application Support/Chromium/Default/Login Data",
            "C:/Users/u/AppData/Roaming/Mozilla/Firefox/Profiles/x/key4.db",
            "C:/Users/u/AppData/Local/Chromium/User Data/Default/Login Data",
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

    #[cfg(unix)]
    #[test]
    fn excludes_non_utf8_claude_auth_file() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        use std::path::PathBuf;
        // The pre-PR matcher read components with `to_str`, so a non-UTF-8
        // name under `.claude` skipped the `auth` pair rule and passed.
        let mut p = PathBuf::from("/home/u/.claude");
        p.push(OsStr::from_bytes(b"auth\xff.json"));
        assert!(is_excluded_secret_path(&p), "expected excluded: {p:?}");
    }

    #[test]
    fn relative_paths_are_matched_by_component() {
        assert!(is_excluded_secret_path(Path::new(
            "project/.ssh/known_hosts"
        )));
        assert!(!is_excluded_secret_path(Path::new("project/ssh")));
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

    #[cfg(unix)]
    #[test]
    fn excludes_non_utf8_sibling_of_pair_rule() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        use std::path::PathBuf;
        // A non-UTF-8 component next to `.claude` or `.cargo` must not hide
        // the credential names from the pair rules.
        let mut claude = PathBuf::from("/home/u/.claude");
        claude.push(OsStr::from_bytes(b".credentials\xff"));
        let mut cargo = PathBuf::from("/home/u/.cargo");
        cargo.push(OsStr::from_bytes(b"credentials\xff.toml"));
        for p in [claude, cargo] {
            assert!(is_excluded_secret_path(&p), "expected excluded: {p:?}");
        }
    }

    #[test]
    fn excludes_secret_names_followed_by_parent_components() {
        for p in [
            "/srv/tls/server.key/..",
            "/srv/app/.env/.",
            "/etc/shadow/..",
        ] {
            assert!(
                is_excluded_secret_path(Path::new(p)),
                "expected excluded: {p}"
            );
        }
        assert!(!is_excluded_secret_path(Path::new("/srv/tls/notes/..")));
    }
}
