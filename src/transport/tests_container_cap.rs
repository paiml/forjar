//! FJ-021: `cap_add` grants named Linux capabilities to a container target,
//! never full `--privileged` (forjar-cookbook#53: a ufw recipe needs only
//! NET_ADMIN, a chown recipe only CHOWN).

use super::container::run_args;
use crate::core::types::ContainerConfig;

fn config(yaml: &str) -> ContainerConfig {
    serde_yaml_ng::from_str(yaml).expect("container config parses")
}

#[test]
fn test_fj021_cap_add_parses_and_defaults_empty() {
    assert!(config("image: img\n").cap_add.is_empty());
    assert_eq!(
        config("image: img\ncap_add: [NET_ADMIN, NET_RAW]\n").cap_add,
        vec!["NET_ADMIN".to_string(), "NET_RAW".to_string()]
    );
}

#[test]
fn test_fj021_cap_add_emits_one_flag_per_cap_without_privileged() {
    let c = config("image: img\ncap_add: [NET_ADMIN, CHOWN]\n");
    let args = run_args(&c, "box", "img").expect("valid caps");
    assert!(
        args.contains(&"--cap-add=NET_ADMIN".to_string()),
        "{args:?}"
    );
    assert!(args.contains(&"--cap-add=CHOWN".to_string()), "{args:?}");
    assert!(!args.contains(&"--privileged".to_string()), "{args:?}");
    assert_eq!(&args[..4], ["run", "-d", "--name", "box"]);
    assert_eq!(&args[args.len() - 3..], ["img", "sleep", "infinity"]);
}

#[test]
fn test_fj021_no_cap_add_emits_no_cap_flag() {
    let args = run_args(&config("image: img\n"), "box", "img").expect("valid");
    assert!(!args.iter().any(|a| a.starts_with("--cap-add")), "{args:?}");
}

#[test]
fn test_fj021_run_args_keep_existing_flags() {
    let c = config(
        "image: img\nprivileged: true\ngpus: all\ndevices: [/dev/kfd]\n\
         group_add: [video]\nvolumes: [/a:/b]\n",
    );
    let args = run_args(&c, "box", "img").expect("valid");
    for want in [
        "--init",
        "--privileged",
        "--gpus",
        "all",
        "--device",
        "/dev/kfd",
        "--group-add",
        "video",
        "-v",
        "/a:/b",
    ] {
        assert!(args.contains(&want.to_string()), "missing {want}: {args:?}");
    }
}

#[test]
fn test_fj021_cap_add_refuses_non_capability_names() {
    for bad in [
        "ALL",
        "--privileged",
        "net admin",
        "",
        "SYS_ADMIN --privileged",
        "net_admin",
        "NET-ADMIN",
    ] {
        let c = ContainerConfig {
            cap_add: vec![bad.to_string()],
            ..config("image: img\n")
        };
        assert!(run_args(&c, "box", "img").is_err(), "accepted {bad:?}");
    }
}
