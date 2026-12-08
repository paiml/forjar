//! `bootable_media` target validation (#713): the pure checks on `media_device`.
//!
//! A target must be a whole-disk `/dev/disk/by-id/usb-*` path, on a removable
//! disk or USB transport, with nothing mounted, no swap, no holder and no
//! ZFS/LVM/md/LUKS signature. Anything else is refused before a byte is written.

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
    /// The disk itself, with no partition table, is currently mounted.
    /// For this and the facts below, `None` means not measured: refused.
    pub whole_disk_mounted: Option<bool>,
    /// The disk or a partition is active swap.
    pub has_active_swap: Option<bool>,
    /// The disk or a partition has a kernel holder (device-mapper or md).
    pub has_holders: Option<bool>,
    /// The disk or a partition carries a ZFS, LVM, md or LUKS member
    /// signature, active or not (an imported ZFS pool shows no holder).
    pub has_member_signature: Option<bool>,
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
    match in_use_reason(facts) {
        Some(why) => Err(refuse(path, &why)),
        None => Ok(()),
    }
}

/// Why writing the disk would destroy something in use or stored on it, or
/// which of those facts nothing measured.
fn in_use_reason(facts: &MediaDiskFacts) -> Option<String> {
    if facts.has_mounted_partition {
        return Some("a partition is mounted; unmount it first".to_string());
    }
    [
        (
            facts.whole_disk_mounted,
            "whole-disk mount",
            "the whole disk is mounted; unmount it first",
        ),
        (
            facts.has_active_swap,
            "active swap",
            "active swap; run swapoff first",
        ),
        (
            facts.has_holders,
            "kernel holders",
            "held by device-mapper or md; close it first",
        ),
        (
            facts.has_member_signature,
            "member signature",
            "carries a ZFS, LVM, md or LUKS signature; wipe it first",
        ),
    ]
    .into_iter()
    .find_map(|(fact, name, why)| match fact {
        Some(true) => Some(why.to_string()),
        Some(false) => None,
        None => Some(format!("{name} not measured")),
    })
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
            whole_disk_mounted: Some(false),
            has_active_swap: Some(false),
            has_holders: Some(false),
            has_member_signature: Some(false),
        }
    }

    type SetFact = fn(&mut MediaDiskFacts, Option<bool>);

    /// A fact that is found, or not measured, refuses the target.
    fn refused_fact(set: SetFact, found: &str, unmeasured: &str) {
        for (value, why) in [(Some(true), found), (None, unmeasured)] {
            let mut f = facts();
            set(&mut f, value);
            assert_refusal(why, validate_media_target(GOOD, &f), why);
        }
    }

    #[test]
    fn refuses_whole_disk_mount() {
        refused_fact(
            |f, v| f.whole_disk_mounted = v,
            "the whole disk is mounted",
            "whole-disk mount not measured",
        );
    }

    #[test]
    fn refuses_active_swap() {
        refused_fact(
            |f, v| f.has_active_swap = v,
            "run swapoff first",
            "active swap not measured",
        );
    }

    #[test]
    fn refuses_held_disk() {
        refused_fact(
            |f, v| f.has_holders = v,
            "held by device-mapper or md",
            "kernel holders not measured",
        );
    }

    #[test]
    fn refuses_storage_member_signature() {
        refused_fact(
            |f, v| f.has_member_signature = v,
            "LUKS signature",
            "member signature not measured",
        );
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
