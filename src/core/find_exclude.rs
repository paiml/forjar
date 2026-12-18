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
    "BraveSoftware",
];

/// Adjacent component sequences excluded as a subtree (ASCII case-insensitive).
const SECRET_DIR_SEQS: &[&[&str]] = &[
    &[".config", "gcloud"],
    &[".config", "gh"],
    &[".docker", "config.json"],
    &[".config", "google-chrome"],
    &[".config", "google-chrome-beta"],
    &[".config", "google-chrome-unstable"],
    &[".config", "chromium"],
    &["snap", "firefox"],
    &["snap", "chromium"],
    &[".var", "app", "com.google.Chrome"],
    &[".var", "app", "org.chromium.Chromium"],
    &[".var", "app", "org.mozilla.firefox"],
    &[".var", "app", "com.brave.Browser"],
    &["com.google.Chrome", "config", "google-chrome"],
    &["org.chromium.Chromium", "config", "chromium"],
    &["Application Support", "Firefox"],
    &["Application Support", "Chromium"],
    &["Application Support", "Google", "Chrome"],
    &["AppData", "Roaming", "Mozilla", "Firefox"],
    &["AppData", "Local", "Chromium"],
    &["AppData", "Local", "Google", "Chrome"],
    &["Firefox", "Profiles"],
    &["Chromium", "User Data"],
    &["Google", "Chrome", "User Data"],
    &["chromium", "Default", "Cookies"],
    &["google-chrome", "Default", "Cookies"],
    &[".config", "microsoft-edge"],
    &[".config", "microsoft-edge-beta"],
    &[".config", "microsoft-edge-dev"],
    &["Microsoft", "Edge", "User Data"],
    &["Library", "Application Support", "Microsoft Edge"],
    &["com.microsoft.Edge"],
    &["microsoft-edge", "Default", "Cookies"],
    &["Microsoft Edge", "Default", "Cookies"],
    &["google-chrome-beta", "Default", "Cookies"],
    &["google-chrome-unstable", "Default", "Cookies"],
    &["Brave-Browser", "Default", "Cookies"],
];

/// File names excluded exactly. Lowercase: the file name is lowercased first.
const SECRET_FILES: &[&str] = &[
    ".netrc",
    ".git-credentials",
    "shadow",
    "gshadow",
    "sudoers",
    "cookies.sqlite",
    "key3.db",
    "key4.db",
    "logins.json",
    "signons.sqlite",
    "login data",
    "login data for account",
];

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
    if in_secret_dir || in_secret_seq || in_credential_pair || in_chromium_cookies(&parts) {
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

/// True when `parts` contains a Chromium-family `Cookies` file inside a profile
/// directory (`<profile>/Network/Cookies`, or `<named_profile>/Cookies` for
/// unambiguous profile directory names excluding bare `Default`).
fn in_chromium_cookies(parts: &[std::borrow::Cow<'_, str>]) -> bool {
    parts.windows(3).any(|w| {
        is_chromium_profile_dir(&w[0])
            && w[1].eq_ignore_ascii_case("network")
            && w[2].eq_ignore_ascii_case("cookies")
    }) || parts
        .windows(2)
        .any(|w| is_unambiguous_chromium_profile_dir(&w[0]) && w[1].eq_ignore_ascii_case("cookies"))
}

/// True when `name` is a Chromium-family profile directory (`Default`,
/// `Guest Profile`, `System Profile`, or `Profile <digits>`).
fn is_chromium_profile_dir(name: &str) -> bool {
    name.eq_ignore_ascii_case("default") || is_unambiguous_chromium_profile_dir(name)
}

/// True when `name` is an unambiguous Chromium-family profile directory
/// (`Guest Profile`, `System Profile`, or `Profile <digits>`).
fn is_unambiguous_chromium_profile_dir(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(lower.as_str(), "guest profile" | "system profile")
        || lower
            .strip_prefix("profile ")
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::{is_excluded_secret_path, last_normal_component};
    use std::ffi::OsStr;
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
            "/home/u/.config/google-chrome/Default/Network/Cookies",
            "/home/u/.config/google-chrome/Default/Preferences",
            "/home/u/.config/chromium/Default/Cookies",
            "/home/u/.config/chromium/Default/Preferences",
            "/home/u/.var/app/com.google.Chrome/config/google-chrome/Default/Cookies",
            "/home/u/.var/app/org.chromium.Chromium/config/chromium/Default/Cookies",
            "/home/u/.var/app/org.mozilla.firefox/.mozilla/firefox/abc.default/key4.db",
            "/home/u/snap/chromium/3000/.config/chromium/Default/Login Data",
            "/home/u/snap/chromium/common/chromium/Default/Cookies",
            "/home/u/snap/firefox/common/.mozilla/firefox/abc.default/key4.db",
            "/home/u/snap/firefox/common/firefox/prefs.js",
            "/home/u/.config/BraveSoftware/Brave-Browser/Default/Login Data",
            "/home/u/.mozilla/firefox/abc.default/key4.db",
            "/home/u/.mozilla/firefox/abc.default/logins.json",
            "/home/u/.mozilla/firefox/abc.default/cookies.sqlite",
            "/home/u/Library/Application Support/Firefox/Profiles/x.default/cookies.sqlite",
            "/home/u/Library/Application Support/Chromium/Default/Login Data",
            "/home/u/Library/Application Support/Google/Chrome/Default/Cookies",
            "C:/Users/u/AppData/Roaming/Mozilla/Firefox/Profiles/x/key4.db",
            "C:/Users/u/AppData/Local/Chromium/User Data/Default/Login Data",
            "C:/Users/u/AppData/Local/Google/Chrome/User Data/Default/Cookies",
            "/mnt/backup/profile/cookies.sqlite",
            "/mnt/backup/profile/key4.db",
            "/mnt/backup/profile/logins.json",
            "/mnt/backup/profile/Login Data",
            "/mnt/backup/chromium/Default/Cookies",
            "/mnt/backup/google-chrome/Default/Cookies",
            "/mnt/backup/google-chrome-beta/Default/Cookies",
            "/mnt/backup/google-chrome-unstable/Default/Cookies",
            "/mnt/backup/Brave-Browser/Default/Cookies",
            "/mnt/backup/microsoft-edge/Default/Cookies",
            "/mnt/backup/Microsoft Edge/Default/Cookies",
            "/home/u/.config/microsoft-edge/Default/Cookies",
            "/home/u/.config/microsoft-edge-beta/Default/Login Data",
            "/home/u/.config/microsoft-edge-dev/Default/Cookies",
            "/home/u/.var/app/com.microsoft.Edge/config/microsoft-edge/Default/Cookies",
            "/home/u/Library/Application Support/Microsoft Edge/Default/Cookies",
            "C:/Users/u/AppData/Local/Microsoft/Edge/User Data/Default/Cookies",
            "/mnt/backup/profile/Default/Network/Cookies",
            "/mnt/backup/profile/Profile 1/Cookies",
            "/mnt/backup/profile/Profile 1/Network/Cookies",
            "/mnt/backup/profile/Guest Profile/Cookies",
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
    fn keeps_browser_named_source_paths() {
        let source_paths = [
            "/home/u/src/chromium/mod.rs",
            "/home/u/src/chromium",
            "/home/u/vendor/firefox/lib.rs",
            "/home/u/vendor/firefox",
            "/home/u/crates/google-chrome/Cargo.toml",
            "/home/u/crates/google-chrome",
            "src/chromium/mod.rs",
            "vendor/firefox/driver.rs",
            "crates/google-chrome/src/lib.rs",
            "/home/u/src/http/cookies/mod.rs",
            "/home/u/src/http/cookies",
            "src/network/cookies/mod.rs",
            "src/network/cookies",
            "/home/u/src/network/cookies/mod.rs",
            "src/default/cookies/mod.rs",
            "src/default/cookies",
            "/home/u/src/default/cookies/mod.rs",
            "src/profile_1/cookies.rs",
            "src/guest_profile/cookies.rs",
            "/home/u/src/chromium/cookies.rs",
            "/home/u/src/firefox.rs",
            "/home/u/config/chromium/build.toml",
        ];
        for p in source_paths {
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

    #[test]
    fn last_normal_component_skips_trailing_dot_components() {
        assert_eq!(
            last_normal_component(Path::new("a/b/c")),
            Some(OsStr::new("c"))
        );
        assert_eq!(
            last_normal_component(Path::new("a/b/..")),
            Some(OsStr::new("b"))
        );
        assert_eq!(
            last_normal_component(Path::new("a/b/.")),
            Some(OsStr::new("b"))
        );
        assert_eq!(
            last_normal_component(Path::new("/srv/tls/server.key/..")),
            Some(OsStr::new("server.key"))
        );
    }

    #[test]
    fn last_normal_component_is_none_without_a_normal_component() {
        assert_eq!(last_normal_component(Path::new("/")), None);
        assert_eq!(last_normal_component(Path::new(".")), None);
        assert_eq!(last_normal_component(Path::new("../..")), None);
        assert_eq!(last_normal_component(Path::new("")), None);
    }
}
