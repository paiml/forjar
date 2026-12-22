//! FJ-2104: the `LayerEntry` sets of an image plan's layers (E13 file-type
//! splitting included). Split out of `build_image.rs`.

use crate::core::store::layer_builder::LayerEntry;
use crate::core::store::overlay_export;
use crate::core::types::{ForjarConfig, ImageBuildPlan, LayerStrategy};

/// Collect LayerEntry sets for each layer in the plan.
pub(super) fn collect_layer_entries(
    plan: &ImageBuildPlan,
    config: &ForjarConfig,
) -> Result<Vec<Vec<LayerEntry>>, String> {
    plan.layers
        .iter()
        .map(|strategy| collect_strategy_entries(strategy, config))
        .collect()
}

fn collect_strategy_entries(
    strategy: &LayerStrategy,
    config: &ForjarConfig,
) -> Result<Vec<LayerEntry>, String> {
    match strategy {
        LayerStrategy::Files { paths } => Ok(collect_file_entries(paths, config)),
        LayerStrategy::Packages { names } => {
            let content = names.join("\n");
            Ok(vec![LayerEntry::file(
                "var/lib/forjar/packages.list",
                content.as_bytes(),
                0o644,
            )])
        }
        LayerStrategy::Build {
            command: _,
            workdir,
        } => collect_build_entries(workdir.as_deref()),
        LayerStrategy::Derivation { store_path } => collect_derivation_entries(store_path),
    }
}

fn collect_file_entries(paths: &[String], config: &ForjarConfig) -> Vec<LayerEntry> {
    paths
        .iter()
        .map(|path| {
            if let Some(res) = config
                .resources
                .values()
                .find(|r| r.path.as_deref() == Some(path))
            {
                let content = res.content.as_deref().unwrap_or("").as_bytes();
                let mode = res
                    .mode
                    .as_deref()
                    .and_then(|m| u32::from_str_radix(m, 8).ok())
                    .unwrap_or(0o644);
                LayerEntry::file(path, content, mode)
            } else {
                LayerEntry::file(path, b"", 0o644)
            }
        })
        .collect()
}

/// FJ-2103: Scan overlay upper dir for Build layer strategy.
fn collect_build_entries(workdir: Option<&str>) -> Result<Vec<LayerEntry>, String> {
    let overlay_dir = workdir
        .map(std::path::Path::new)
        .unwrap_or_else(|| std::path::Path::new("/tmp/forjar-overlay"));
    if overlay_dir.exists() {
        let scan = overlay_export::scan_overlay_upper(overlay_dir, overlay_dir)
            .map_err(|e| format!("overlay scan: {e}"))?;
        Ok(overlay_export::merge_overlay_entries(&scan))
    } else {
        Ok(vec![])
    }
}

/// Scan derivation store path for layer entries.
fn collect_derivation_entries(store_path: &str) -> Result<Vec<LayerEntry>, String> {
    let p = std::path::Path::new(store_path);
    if p.exists() {
        let scan = overlay_export::scan_overlay_upper(p, p)
            .map_err(|e| format!("derivation scan: {e}"))?;
        Ok(scan.entries)
    } else {
        Ok(vec![])
    }
}

/// E13: Split file paths into config and app layers.
///
/// Config files (yaml, toml, json, conf, cfg, ini, env, properties)
/// go to a separate layer from application binaries. This provides
/// better cache reuse since configs change more frequently than binaries.
pub(super) fn split_paths_by_type(paths: &[String]) -> (Vec<String>, Vec<String>) {
    let config_exts = [
        ".yaml",
        ".yml",
        ".toml",
        ".json",
        ".conf",
        ".cfg",
        ".ini",
        ".env",
        ".properties",
    ];
    let mut config_paths = Vec::new();
    let mut app_paths = Vec::new();
    for path in paths {
        let lower = path.to_lowercase();
        if config_exts.iter().any(|ext| lower.ends_with(ext)) {
            config_paths.push(path.clone());
        } else {
            app_paths.push(path.clone());
        }
    }
    (config_paths, app_paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::Resource;

    fn config_with(path: &str, content: Option<&str>, mode: Option<&str>) -> ForjarConfig {
        let mut config = ForjarConfig::default();
        config.resources.insert(
            "res".to_string(),
            Resource {
                path: Some(path.to_string()),
                content: content.map(str::to_string),
                mode: mode.map(str::to_string),
                ..Default::default()
            },
        );
        config
    }

    fn entry_for(path: &str, config: &ForjarConfig) -> LayerEntry {
        collect_file_entries(&[path.to_string()], config)
            .into_iter()
            .next()
            .expect("one path gives one entry")
    }

    #[test]
    fn matched_resource_supplies_its_content_and_octal_mode() {
        let config = config_with("/srv/media/a.conf", Some("alpha"), Some("600"));
        let e = entry_for("/srv/media/a.conf", &config);
        // Layer entries are relative: the leading slash is dropped.
        assert_eq!(e.path, "srv/media/a.conf");
        assert_eq!(e.content, b"alpha".to_vec());
        assert_eq!(e.mode, 0o600);

        let config = config_with("/srv/media/b.conf", Some("beta!"), Some("755"));
        let e = entry_for("/srv/media/b.conf", &config);
        assert_eq!(e.content, b"beta!".to_vec());
        assert_eq!(e.mode, 0o755);
    }

    #[test]
    fn mode_parses_octal_up_to_777_and_rejects_778() {
        let edge = config_with("/srv/media/c.conf", None, Some("777"));
        assert_eq!(entry_for("/srv/media/c.conf", &edge).mode, 0o777);
        let bad = config_with("/srv/media/d.conf", None, Some("778"));
        assert_eq!(entry_for("/srv/media/d.conf", &bad).mode, 0o644);
    }

    #[test]
    fn unmatched_path_becomes_an_empty_default_file() {
        let config = config_with("/srv/media/a.conf", Some("alpha"), Some("600"));
        let e = entry_for("/srv/media/other.conf", &config);
        assert_eq!(e.path, "srv/media/other.conf");
        assert!(e.content.is_empty());
        assert_eq!(e.mode, 0o644);
    }

    #[test]
    fn matched_resource_without_content_is_empty_but_keeps_its_mode() {
        let config = config_with("/srv/media/n.conf", None, Some("640"));
        let e = entry_for("/srv/media/n.conf", &config);
        assert!(e.content.is_empty());
        assert_eq!(e.mode, 0o640);
    }

    #[test]
    fn matched_resource_without_mode_defaults_to_0644() {
        let config = config_with("/srv/media/m.conf", Some("gamma"), None);
        let e = entry_for("/srv/media/m.conf", &config);
        assert_eq!(e.content, b"gamma".to_vec());
        assert_eq!(e.mode, 0o644);
    }

    #[test]
    fn one_entry_per_path_in_the_order_given() {
        let config = config_with("/srv/media/a.conf", Some("alpha"), Some("600"));
        let paths = [
            "/srv/media/z.conf".to_string(),
            "/srv/media/a.conf".to_string(),
        ];
        let e = collect_file_entries(&paths, &config);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].path, "srv/media/z.conf");
        assert_eq!(e[0].mode, 0o644);
        assert_eq!(e[1].path, "srv/media/a.conf");
        assert_eq!(e[1].mode, 0o600);
    }
}
