//! The `file` resource's content and mode assertions, split out of `file.rs`
//! to hold that file under its line ceiling.

use super::file::read_source_file;
use crate::core::shell_escape::sh_squote;
use crate::core::types::Resource;
use crate::resources::verdict;

pub(super) fn content(resource: &Resource, p: &str) -> Option<String> {
    let bytes = match declared_bytes(resource)? {
        Ok(bytes) => bytes,
        Err(e) => return Some(verdict::always_diverged(&format!("unreadable source: {e}"))),
    };
    let want = sha256_hex(&bytes);
    Some(verdict::assert_that(
        &format!(
            "forjar_sha=$( {{ sha256sum {p} 2>/dev/null || shasum -a 256 {p} 2>/dev/null; }} | cut -d' ' -f1)\n  [ \"$forjar_sha\" = '{want}' ]"
        ),
        "content:declared",
        "stale:content",
    ))
}

pub(super) fn mode(
    resource: &Resource,
    p: &str,
    octal_mode: fn(&str) -> Option<String>,
) -> Option<String> {
    let mode = resource.mode.as_deref().and_then(octal_mode)?;
    Some(verdict::assert_that(
        &format!(
            "forjar_mode=$(stat -c %a {p} 2>/dev/null || stat -f %Lp {p} 2>/dev/null)\n  [ \"$forjar_mode\" = {} ]",
            sh_squote(&mode)
        ),
        "mode:declared",
        "stale:mode",
    ))
}

/// The bytes the apply script would write, or `None` when the resource
/// declares no content (existence is then the whole declaration).
fn declared_bytes(resource: &Resource) -> Option<Result<Vec<u8>, String>> {
    if let Some(ref source) = resource.source {
        Some(read_source_file(source))
    } else {
        resource.content.as_ref().map(|c| Ok(c.as_bytes().to_vec()))
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(m: &str) -> Option<String> {
        Some(m.to_string())
    }

    fn reject_all(_: &str) -> Option<String> {
        None
    }

    fn with_mode(mode: &str) -> Resource {
        Resource {
            mode: Some(mode.to_string()),
            ..Default::default()
        }
    }

    fn with_content(content: &str) -> Resource {
        Resource {
            content: Some(content.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn mode_script_compares_the_stat_output_with_the_declared_mode() {
        let a = mode(&with_mode("0644"), "/srv/media/a.txt", identity).unwrap();
        assert!(a.contains("stat -c %a /srv/media/a.txt"));
        assert!(a.contains("= '0644' ]"));
        assert!(a.contains("'stale:mode'"));
        assert!(a.contains("'mode:declared'"));
        assert!(a.contains("stat -f %Lp /srv/media/a.txt"));

        let b = mode(&with_mode("0600"), "/srv/media/b.txt", identity).unwrap();
        assert!(b.contains("stat -c %a /srv/media/b.txt"));
        assert!(b.contains("= '0600' ]"));
        assert!(!b.contains("'0644'"));
    }

    #[test]
    fn mode_is_none_without_a_declared_mode() {
        assert!(mode(&Resource::default(), "/srv/media/a.txt", identity).is_none());
    }

    #[test]
    fn mode_is_none_when_the_octal_mapping_rejects_the_declared_mode() {
        assert!(mode(&with_mode("0644"), "/srv/media/a.txt", reject_all).is_none());
        assert!(mode(&with_mode("0644"), "/srv/media/a.txt", identity).is_some());
    }

    #[test]
    fn content_script_pins_the_sha256_of_the_declared_bytes() {
        let abc = content(&with_content("abc"), "/srv/media/a.txt").unwrap();
        assert!(abc.contains("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        assert!(abc.contains("'stale:content'"));
        assert!(abc.contains("'content:declared'"));
        assert!(abc.contains("sha256sum /srv/media/a.txt"));
        assert!(abc.contains("shasum -a 256 /srv/media/a.txt"));

        let empty = content(&with_content(""), "/srv/media/a.txt").unwrap();
        assert!(empty.contains("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"));
        assert!(!empty.contains("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
    }

    #[test]
    fn content_is_none_without_source_or_content() {
        assert!(content(&Resource::default(), "/srv/media/a.txt").is_none());
    }
}
