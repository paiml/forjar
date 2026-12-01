//! #1383: `plan --why` tag filter. Only resources carrying the tag explain.

use super::collect_why_reasons;
use crate::core::types;
use std::collections::HashMap;

fn config() -> types::ForjarConfig {
    let yaml = "version: '1.0'
name: why-filter
machines:
  localhost:
    hostname: localhost
    addr: 127.0.0.1
resources:
  web:
    type: file
    machine: localhost
    path: /tmp/forjar-why-web
    content: a
    tags: [web]
  db:
    type: file
    machine: localhost
    path: /tmp/forjar-why-db
    content: b
    tags: [db]
";
    serde_yaml_ng::from_str(yaml).expect("fixture parses")
}

#[test]
fn tag_filter_keeps_only_tagged_resources() {
    let cfg = config();
    let order = vec!["web".to_string(), "db".to_string()];
    let locks = HashMap::new();
    let all = collect_why_reasons(&cfg, &locks, &order, None);
    assert_eq!(all.len(), 2, "no filter explains both resources");
    let web = collect_why_reasons(&cfg, &locks, &order, Some("web"));
    assert_eq!(web.len(), 1, "tag web selects one resource");
    assert_eq!(web[0].resource_id, "web");
}

#[test]
fn tag_filter_with_no_match_yields_nothing() {
    let cfg = config();
    let order = vec!["web".to_string(), "db".to_string()];
    let locks = HashMap::new();
    assert!(collect_why_reasons(&cfg, &locks, &order, Some("nope")).is_empty());
}
