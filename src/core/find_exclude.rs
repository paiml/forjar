//! Secret-path exclusion for the find walker.
//!
//! The walker asks this matcher before it stats or reads a path, so key
//! material, credential files and dotenv files never enter the index.
//! The matcher is pure: it looks only at the path text.

use std::path::Path;

/// Directory names whose whole subtree is excluded.
const SECRET_DIRS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".password-store",
];

/// File names excluded exactly.
const SECRET_FILES: &[&str] = &[".netrc", ".git-credentials", "shadow", "gshadow", "sudoers"];

/// Name prefixes of SSH private and public key files.
const SECRET_KEY_PREFIXES: &[&str] = &["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];

/// File extensions that mark key or keystore material.
const SECRET_EXTENSIONS: &[&str] = &["pem", "key", "p12", "pfx", "kdbx"];

/// Returns true when `path` must be excluded from the find index.
///
/// A path is excluded when any of its components is a secret directory, or
/// when its file name is secret material (a dotenv file, an SSH key, a
/// shadow or sudoers file, or a key or keystore by extension).
pub fn is_excluded_secret_path(path: &Path) -> bool {
    let in_secret_dir = path
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .any(|c| SECRET_DIRS.contains(&c));
    if in_secret_dir {
        return true;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if SECRET_FILES.contains(&name) {
        return true;
    }
    if name == ".env" || name.starts_with(".env.") {
        return true;
    }
    if SECRET_KEY_PREFIXES.iter().any(|p| name.starts_with(p)) {
        return true;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SECRET_EXTENSIONS.contains(&e))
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
}
