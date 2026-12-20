//! Instance key and ownership key for `cloud_instance`.

use super::{ami, profile, CloudInstance};

/// Suffix for multi-type fleets; empty for a single type (byte-identical to today).
fn type_tail(types: &[String]) -> String {
    if types.len() <= 1 {
        return String::new();
    }
    let h = crate::tripwire::hasher::hash_string(&types.join(","));
    format!("@t{}", &h["blake3:".len()..][..12])
}

/// Idempotency key (`name@region@digest12`): the resource's own name, its region and the first 12 hex
/// digits of the image digest, then the `cloud_ami`, placement, storage, profile and multi-type tails when declared. Two declarations
/// get the same key only if they share a name (refused by [`validate_unique_names`]).
pub(super) fn key_of(s: &CloudInstance) -> String {
    let digest = s.image.rsplit_once("@sha256:").map_or("", |(_, d)| d);
    let head = format!("{}@{}@{}", s.name, s.region, &digest[..12]);
    head + &ami::key_tail(&s.ami)
        + &s.placement.key_suffix()
        + &s.storage.key_suffix()
        + &profile::key_tail(&s.profile)
        + &type_tail(&s.instance_types)
}

/// Ownership key for teardown: name plus region, stable across image changes.
/// `@` joins the parts: neither the name nor the region allow-list can contain
/// it, so two different (name, region) pairs never give the same string.
pub(super) fn owner_of(s: &CloudInstance) -> String {
    format!("{}@{}", s.name, s.region)
}

#[cfg(test)]
mod tests {
    use super::type_tail;

    fn types(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_type_and_one_type_add_no_tail() {
        assert_eq!(type_tail(&types(&[])), "");
        assert_eq!(type_tail(&types(&["m5.large"])), "");
    }

    #[test]
    fn two_types_add_the_first_twelve_digits_of_their_list_hash() {
        // blake3 of "m5.large,c5.xlarge" starts eb9343a6611a6b58.
        assert_eq!(
            type_tail(&types(&["m5.large", "c5.xlarge"])),
            "@teb9343a6611a"
        );
    }

    #[test]
    fn three_types_hash_their_comma_joined_list() {
        // blake3 of "t3.micro,t3a.micro,m6i.large" starts 571827200e91b9cb.
        assert_eq!(
            type_tail(&types(&["t3.micro", "t3a.micro", "m6i.large"])),
            "@t571827200e91"
        );
    }
}
