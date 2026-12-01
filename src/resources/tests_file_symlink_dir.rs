//! #1444: a symlink apply refuses to replace a real directory.
use super::file::apply_script;
use crate::core::types::Resource;

#[test]
fn symlink_apply_refuses_real_directory() {
    let yaml = "type: file\npath: /opt/app/current\nstate: symlink\ntarget: /opt/app/v2";
    let r: Resource = serde_yaml_ng::from_str(yaml).unwrap();
    let script = apply_script(&r);
    let guard = script
        .find("is a directory; state: symlink will not replace it")
        .unwrap_or_else(|| panic!("no directory guard before ln: {script}"));
    let ln = script.find("ln -sfn").expect("ln -sfn present");
    assert!(guard < ln, "guard must precede ln -sfn: {script}");
}
