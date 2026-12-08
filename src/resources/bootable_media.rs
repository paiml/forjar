//! `bootable_media` target validation (#713): the pure checks on `media_device`.
//!
//! A target must be a whole-disk `/dev/disk/by-id/usb-*` path, on a removable
//! disk or USB transport, with no mounted partition. Anything else is refused
//! before a byte is written.

use crate::core::error::ForjarError;

/// Facts read from the host about the target disk (supplied by the caller).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaDiskFacts {
    /// The kernel reports the disk as removable.
    pub removable: bool,
    /// The disk is attached over a USB transport.
    pub usb_transport: bool,
    /// Any partition of the disk is currently mounted.
    pub has_mounted_partition: bool,
}

/// Validate the shape of a `media_device` path.
pub fn validate_media_device_path(path: &str) -> Result<(), ForjarError> {
    let Some(name) = path.strip_prefix("/dev/disk/by-id/") else {
        return Err(refuse(path, "must be a /dev/disk/by-id/usb-* path"));
    };
    if !name.strip_prefix("usb-").is_some_and(is_device_id) {
        return Err(refuse(path, "must be a /dev/disk/by-id/usb-* path"));
    }
    if is_partition_name(name) {
        return Err(refuse(path, "names a partition; use the whole disk"));
    }
    Ok(())
}

/// A refused target is a validation error.
fn refuse(path: &str, why: &str) -> ForjarError {
    ForjarError::validation(format!("media_device {path}: {why}"))
}

/// What follows `usb-` must name a device: at least one ASCII letter or digit,
/// and only ASCII characters udev leaves unescaped (no `/`, space or glob).
/// Escaped or non-ASCII names are refused rather than guessed at.
fn is_device_id(id: &str) -> bool {
    id.bytes().any(|b| b.is_ascii_alphanumeric())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"#+-.:=@_".contains(&b))
}

/// A by-id partition link ends in `-partN`.
fn is_partition_name(name: &str) -> bool {
    match name.rsplit_once("-part") {
        Some((_, n)) => !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()),
        None => false,
    }
}

/// Validate the path and the disk facts together.
pub fn validate_media_target(path: &str, facts: &MediaDiskFacts) -> Result<(), ForjarError> {
    validate_media_device_path(path)?;
    if !facts.removable && !facts.usb_transport {
        let why = "disk is neither removable nor on a USB transport";
        return Err(refuse(path, why));
    }
    if facts.has_mounted_partition {
        return Err(refuse(path, "a partition is mounted; unmount it first"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::error::ErrorClass;

    const GOOD: &str = "/dev/disk/by-id/usb-SanDisk_Ultra_1234-0:0";

    fn facts() -> MediaDiskFacts {
        MediaDiskFacts {
            removable: true,
            usb_transport: true,
            has_mounted_partition: false,
        }
    }

    #[test]
    fn accepts_whole_disk_usb_by_id() {
        assert!(validate_media_device_path(GOOD).is_ok());
        assert!(validate_media_target(GOOD, &facts()).is_ok());
    }

    const SHAPE: &str = "must be a /dev/disk/by-id/usb-* path";
    const PARTITION: &str = "names a partition";

    fn assert_refusal(case: &str, result: Result<(), ForjarError>, why: &str) {
        let Err(e) = result else {
            panic!("{case:?} was accepted");
        };
        assert_eq!(e.class(), ErrorClass::Validation, "{case:?}: {e}");
        assert!(e.to_string().contains(why), "{case:?}: {e}");
    }

    #[test]
    fn refuses_dev_sdx() {
        let r = validate_media_device_path("/dev/sdb");
        assert_refusal("/dev/sdb", r, SHAPE);
    }

    #[test]
    fn refuses_partition_path() {
        let e = validate_media_device_path("/dev/disk/by-id/usb-SanDisk_Ultra_1234-0:0-part1")
            .unwrap_err();
        assert_eq!(e.class(), ErrorClass::Validation);
        assert!(e.to_string().contains("partition"));
    }

    #[test]
    fn refuses_non_usb_by_id() {
        refused(SHAPE, &["nvme-Samsung_980", "usb-x/../../sda"]);
    }

    fn refused(why: &str, suffixes: &[&str]) {
        for s in suffixes {
            let path = format!("/dev/disk/by-id/{s}");
            assert_refusal(&path, validate_media_device_path(&path), why);
        }
    }

    #[test]
    fn refuses_usb_prefix_without_a_device_name() {
        refused(
            SHAPE,
            &["usb-", "usb-.", "usb-..", "usb--", "usb-_", "usb-:"],
        );
    }

    #[test]
    fn refuses_characters_udev_never_leaves_in_a_link_name() {
        refused(
            SHAPE,
            &["usb-*", "usb-SanDisk*", "usb-SanDisk_?", "usb-[a]"],
        );
        refused(SHAPE, &["usb-a b", "usb-a ", "usb-a\n", "usb-a\0"]);
        refused(SHAPE, &["usb-a;reboot", "usb-$X", "usb-a\\b"]);
    }

    #[test]
    fn refuses_bare_partition_suffix_and_trailing_slash() {
        refused(PARTITION, &["usb-part1", "usb--part1"]);
        refused(SHAPE, &["usb-/", "usb-SanDisk_1234-0:0/"]);
    }

    #[test]
    fn accepts_name_with_empty_vendor() {
        let p = "/dev/disk/by-id/usb-_USB_DISK_2.0_0708-0:0";
        assert!(validate_media_device_path(p).is_ok());
    }

    #[test]
    fn refuses_non_removable_non_usb_disk() {
        let mut f = facts();
        f.removable = false;
        f.usb_transport = false;
        let r = validate_media_target(GOOD, &f);
        assert_refusal(GOOD, r, "neither removable nor on a USB transport");
        f.usb_transport = true;
        assert!(validate_media_target(GOOD, &f).is_ok());
    }

    #[test]
    fn refuses_mounted_partition() {
        let mut f = facts();
        f.has_mounted_partition = true;
        let e = validate_media_target(GOOD, &f).unwrap_err();
        assert_eq!(e.class(), ErrorClass::Validation);
        assert!(e.to_string().contains("mounted"));
    }
}
