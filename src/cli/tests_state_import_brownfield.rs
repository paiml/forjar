//! Tests: FJ-1423 brownfield state import.

#![allow(unused_imports)]
use super::helpers::*;
use super::state_import_brownfield::*;
use std::path::Path;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_dpkg_packages() {
        let content =
            "Package: curl\nStatus: install ok installed\n\nPackage: vim\nStatus: install ok installed\n";
        let pkgs = parse_dpkg_packages(content);
        assert_eq!(pkgs, vec!["curl", "vim"]);
    }

    #[test]
    fn a_held_package_is_imported_and_a_removed_one_not() {
        let content = "Package: jre\nStatus: hold ok installed\n\nPackage: gone\nStatus: deinstall ok config-files\n";
        assert_eq!(parse_dpkg_packages(content), ["jre"]);
    }

    #[test]
    fn test_parse_dpkg_empty() {
        let pkgs = parse_dpkg_packages("");
        assert!(pkgs.is_empty());
    }

    #[test]
    fn test_generate_config_basic() {
        let resources = vec![DiscoveredResource {
            id: "pkg-curl".to_string(),
            resource_type: "package".to_string(),
            properties: {
                let mut m = std::collections::BTreeMap::new();
                m.insert("provider".to_string(), "apt".to_string());
                m
            },
            source: "dpkg".to_string(),
        }];
        let config = generate_config("local", &resources);
        assert!(config.contains("version: \"1.0\""));
        assert!(config.contains("pkg-curl:"));
        assert!(config.contains("type: package"));
        assert!(config.contains("packages: [curl]"));
    }

    #[test]
    fn test_generate_config_empty() {
        let config = generate_config("test-host", &[]);
        assert!(config.contains("name: imported-test-host"));
        assert!(config.contains("resources:"));
    }

    #[test]
    fn test_parse_resource_type() {
        use crate::core::types::ResourceType;
        assert!(matches!(
            parse_resource_type("package"),
            Some(ResourceType::Package)
        ));
        assert!(matches!(
            parse_resource_type("pkg"),
            Some(ResourceType::Package)
        ));
        assert!(matches!(
            parse_resource_type("service"),
            Some(ResourceType::Service)
        ));
        assert!(matches!(
            parse_resource_type("file"),
            Some(ResourceType::File)
        ));
        assert!(matches!(
            parse_resource_type("docker"),
            Some(ResourceType::Docker)
        ));
        assert!(parse_resource_type("unknown").is_none());
    }

    #[test]
    fn test_import_brownfield_basic() {
        let result = cmd_import_brownfield("localhost", &[], None, false);
        assert!(result.is_ok());
    }

    #[test]
    fn test_import_brownfield_json() {
        let result = cmd_import_brownfield("test-host", &["package".to_string()], None, true);
        assert!(result.is_ok());
    }

    #[test]
    fn test_import_brownfield_with_output() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("imported.yaml");
        let result = cmd_import_brownfield("local", &[], Some(&output), false);
        assert!(result.is_ok());
        assert!(output.exists());
    }

    #[test]
    fn test_discovered_resource_serde() {
        let r = DiscoveredResource {
            id: "pkg-curl".to_string(),
            resource_type: "package".to_string(),
            properties: std::collections::BTreeMap::new(),
            source: "dpkg".to_string(),
        };
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"source\":\"dpkg\""));
    }
}

/// #1405: one basename in two scanned directories gives two distinct resource keys.
#[test]
fn brownfield_file_ids_unique_across_dirs() {
    let base = tempfile::tempdir().unwrap();
    for d in ["a", "b"] {
        let dir = base.path().join(d);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("x.conf"), "x").unwrap();
    }
    let mut res = Vec::new();
    discover_dir_files(&mut res, &base.path().join("a"));
    discover_dir_files(&mut res, &base.path().join("b"));
    let ids: Vec<String> = res.iter().map(|r| r.id.clone()).collect();
    assert_eq!(ids, vec!["file-a-x-conf".to_string(), "file-b-x-conf".to_string()]);
}

/// #1406: a brownfield service is written with the `name` validation requires.
#[test]
fn brownfield_service_yaml_has_name() {
    let resources = vec![DiscoveredResource {
        id: "svc-nginx".to_string(),
        resource_type: "service".to_string(),
        properties: {
            let mut m = std::collections::BTreeMap::new();
            m.insert("unit".to_string(), "nginx.service".to_string());
            m
        },
        source: "systemd".to_string(),
    }];
    let yaml = generate_config("m1", &resources);
    assert!(yaml.contains("\n    name: nginx\n"), "service has no name:\n{yaml}");
}

/// #1403: a removed-but-not-purged package (`deinstall`) is not imported.
#[test]
fn parse_dpkg_skips_removed_packages() {
    let content = "Package: curl\nStatus: install ok installed\n\nPackage: gone\nStatus: deinstall ok config-files\n";
    assert_eq!(parse_dpkg_packages(content), vec!["curl".to_string()]);
}

/// #1404: a mistyped --scan type is an error that names the value, not an empty import.
#[test]
fn brownfield_unknown_scan_type_is_error() {
    let err = cmd_import_brownfield("m", &["pakage".to_string()], None, false)
        .expect_err("unknown scan type must fail");
    assert!(err.contains("pakage"), "error does not name the value: {err}");
}
