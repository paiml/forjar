//! M23b (USF 12a, section 4f): per-host forjar metric files and the thresholds they will be checked against.
//!
//! This module renders one host's Prometheus-text metric file (`forjar_<host>.prom`) and writes it by atomic rename.
//! Apply writes it when `policy.metrics_dir` is set (M23c). A write that fails is reported on stderr and the apply
//! exit code is unchanged. No listening port, no daemon.

use std::path::{Path, PathBuf};

/// Metrics one apply (or plan) leaves for one host.
#[derive(Debug, Clone, PartialEq)]
pub struct HostMetrics {
    pub host: String,
    pub last_apply_ok: bool,
    pub apply_duration_s: f64,
    pub drift_found: u32,
    pub resources_changed: u32,
    pub last_success_unix: u64,
}

impl HostMetrics {
    /// The metrics one apply leaves for one host. A failed apply keeps `prev_success`, the last success stamp on disk.
    #[allow(clippy::too_many_arguments)]
    pub fn from_apply(
        host: &str,
        converged: u32,
        failed: u32,
        duration_s: f64,
        drift_found: u32,
        now_unix: u64,
        prev_success: u64,
    ) -> Self {
        let ok = failed == 0;
        Self {
            host: host.into(),
            last_apply_ok: ok,
            apply_duration_s: duration_s,
            drift_found,
            resources_changed: converged,
            last_success_unix: if ok { now_unix } else { prev_success },
        }
    }
}

/// Thresholds for a host's metrics, from the `policy.metrics_*` keys. An unset key never breaches.
/// Apply checks them (M23d); plan and `forjar check` do not yet (follow-up work).
#[derive(Debug, Clone, PartialEq)]
pub struct Thresholds {
    pub max_apply_duration_s: f64,
    pub max_drift: u32,
}

impl Thresholds {
    /// The thresholds the policy keys set. An unset key becomes the value that never breaches.
    pub fn from_policy(max_apply_duration_s: Option<f64>, max_drift: Option<u32>) -> Self {
        Self {
            max_apply_duration_s: max_apply_duration_s.unwrap_or(f64::INFINITY),
            max_drift: max_drift.unwrap_or(u32::MAX),
        }
    }
}

/// Prometheus text exposition for one host.
pub fn render(m: &HostMetrics) -> String {
    let h = &m.host;
    let ok = u8::from(m.last_apply_ok);
    format!(
        "# TYPE forjar_apply_result gauge\nforjar_apply_result{{host=\"{h}\"}} {ok}\n\
         # TYPE forjar_apply_duration_seconds gauge\nforjar_apply_duration_seconds{{host=\"{h}\"}} {}\n\
         # TYPE forjar_drift_found gauge\nforjar_drift_found{{host=\"{h}\"}} {}\n\
         # TYPE forjar_resources_changed gauge\nforjar_resources_changed{{host=\"{h}\"}} {}\n\
         # TYPE forjar_last_success_timestamp_seconds gauge\nforjar_last_success_timestamp_seconds{{host=\"{h}\"}} {}\n",
        m.apply_duration_s, m.drift_found, m.resources_changed, m.last_success_unix
    )
}

/// A host label is `[A-Za-z0-9_.-]+`; anything else is refused before a file is named.
pub fn valid_host(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The last-success stamp in `dir`'s `forjar_<host>.prom`; 0 when there is none, it cannot be read, or the label is refused.
pub fn last_success_of(dir: &Path, host: &str) -> u64 {
    if !valid_host(host) {
        return 0;
    }
    std::fs::read_to_string(dir.join(format!("forjar_{host}.prom")))
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("forjar_last_success_timestamp_seconds{"))
                .and_then(|l| l.rsplit(' ').next()?.parse().ok())
        })
        .unwrap_or(0)
}

/// Write `forjar_<host>.prom` under `dir` by temp file + rename. Returns the final path.
pub fn write_metric_file(dir: &Path, m: &HostMetrics) -> Result<PathBuf, String> {
    if !valid_host(&m.host) {
        return Err(format!("host label refused: {:?}", m.host));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let dst = dir.join(format!("forjar_{}.prom", m.host));
    let tmp = dir.join(format!(".forjar_{}.prom.tmp", m.host));
    std::fs::write(&tmp, render(m)).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &dst).map_err(|e| format!("rename {}: {e}", dst.display()))?;
    Ok(dst)
}

/// One line per breach of a configured threshold; empty when the host is within every threshold.
/// A failed apply is not a threshold, so it never breaches here: the apply exit code reports it.
pub fn breaches(m: &HostMetrics, t: &Thresholds) -> Vec<String> {
    let mut out = Vec::new();
    if m.apply_duration_s > t.max_apply_duration_s {
        out.push(format!(
            "{}: apply {:.1}s > {:.1}s",
            m.host, m.apply_duration_s, t.max_apply_duration_s
        ));
    }
    if m.drift_found > t.max_drift {
        out.push(format!(
            "{}: drift {} > {}",
            m.host, m.drift_found, t.max_drift
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(d: f64, ok: bool, drift: u32) -> HostMetrics {
        HostMetrics {
            host: "intel".into(),
            last_apply_ok: ok,
            apply_duration_s: d,
            drift_found: drift,
            resources_changed: 3,
            last_success_unix: 1764576000,
        }
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hm-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    const FIXTURE: &str = "# TYPE forjar_apply_result gauge\n\
forjar_apply_result{host=\"intel\"} 1\n\
# TYPE forjar_apply_duration_seconds gauge\n\
forjar_apply_duration_seconds{host=\"intel\"} 42.5\n\
# TYPE forjar_drift_found gauge\n\
forjar_drift_found{host=\"intel\"} 0\n\
# TYPE forjar_resources_changed gauge\n\
forjar_resources_changed{host=\"intel\"} 3\n\
# TYPE forjar_last_success_timestamp_seconds gauge\n\
forjar_last_success_timestamp_seconds{host=\"intel\"} 1764576000\n";

    #[test]
    fn render_matches_fixture() {
        assert_eq!(render(&host(42.5, true, 0)), FIXTURE);
    }

    #[test]
    fn failed_apply_renders_zero() {
        assert!(render(&host(1.0, false, 0)).contains("forjar_apply_result{host=\"intel\"} 0\n"));
    }

    #[test]
    fn write_replaces_by_rename_and_leaves_no_temp() {
        let d = dir("rename");
        write_metric_file(&d, &host(10.0, true, 0)).unwrap();
        let p = write_metric_file(&d, &host(42.5, true, 0)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), FIXTURE);
        let names: Vec<_> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "temp file left behind: {names:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn hostile_host_label_writes_nothing() {
        let d = dir("label");
        let mut m = host(1.0, true, 0);
        m.host = "a\"}\nevil".into();
        assert!(write_metric_file(&d, &m).is_err());
        assert!(!d.exists() || std::fs::read_dir(&d).unwrap().next().is_none());
    }

    #[test]
    fn unwritable_target_is_an_error_not_silence() {
        let f = std::env::temp_dir().join(format!("hm-file-{}", std::process::id()));
        std::fs::write(&f, "x").unwrap();
        assert!(write_metric_file(&f.join("sub"), &host(1.0, true, 0)).is_err());
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn from_apply_maps_counts_and_keeps_the_last_success_on_failure() {
        let ok = HostMetrics::from_apply("intel", 3, 0, 42.5, 2, 1764576000, 1);
        assert!(ok.last_apply_ok && ok.resources_changed == 3 && ok.drift_found == 2);
        assert!(ok.apply_duration_s == 42.5 && ok.last_success_unix == 1764576000);
        let bad = HostMetrics::from_apply("intel", 1, 1, 9.0, 0, 1764576000, 1700000000);
        assert!(!bad.last_apply_ok);
        assert_eq!(bad.last_success_unix, 1700000000);
    }

    #[test]
    fn last_success_is_read_back_and_refused_for_a_hostile_label() {
        let d = dir("prev");
        write_metric_file(&d, &host(1.0, true, 0)).unwrap();
        assert_eq!(last_success_of(&d, "intel"), 1764576000);
        assert_eq!(last_success_of(&d, "absent"), 0);
        assert_eq!(last_success_of(&d, "a/../b"), 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn planted_slow_apply_breaches_and_baseline_does_not() {
        let t = Thresholds {
            max_apply_duration_s: 120.0,
            max_drift: 0,
        };
        assert!(
            breaches(&host(60.0, true, 0), &t).is_empty(),
            "baseline flagged"
        );
        let b = breaches(&host(180.0, true, 0), &t);
        assert_eq!(b.len(), 1, "planted 3x apply not flagged: {b:?}");
        assert!(b[0].contains("apply 180.0s > 120.0s"));
    }

    #[test]
    fn unset_policy_thresholds_never_breach() {
        let t = Thresholds::from_policy(None, None);
        assert!(breaches(&host(1.0e9, true, u32::MAX - 1), &t).is_empty());
        assert!(
            breaches(&host(1.0e9, false, u32::MAX - 1), &t).is_empty(),
            "a failed apply with no thresholds set is not a breach"
        );
    }

    #[test]
    fn set_policy_thresholds_breach_only_when_exceeded() {
        let t = Thresholds::from_policy(Some(120.0), Some(2));
        assert_eq!(t.max_apply_duration_s, 120.0);
        assert_eq!(t.max_drift, 2);
        assert!(
            breaches(&host(120.0, true, 2), &t).is_empty(),
            "at the limit flagged"
        );
        assert_eq!(breaches(&host(120.5, true, 2), &t).len(), 1);
        assert_eq!(breaches(&host(120.0, true, 3), &t).len(), 1);
    }

    #[test]
    fn drift_breaches_and_a_failed_apply_alone_does_not() {
        let t = Thresholds {
            max_apply_duration_s: 120.0,
            max_drift: 2,
        };
        assert!(breaches(&host(1.0, false, 0), &t).is_empty());
        assert_eq!(breaches(&host(1.0, true, 5), &t).len(), 1);
    }
}
