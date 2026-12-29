//! Example: Metric threshold polling and system metric collection (FJ-3105)
//!
//! Demonstrates metric threshold evaluation with consecutive
//! violation tracking, plus live system metric collection via
//! the `metric_collector` module.
//!
//! ```bash
//! cargo run --example metric_threshold
//! ```

use forjar::core::metric_collector;
use forjar::core::metric_source::{self, MetricThreshold, ThresholdOp, ThresholdTracker};
use std::collections::HashMap;

fn print_live_metrics(live_metrics: &HashMap<String, f64>) {
    println!("1. Live System Metrics (metric_collector):");
    if live_metrics.is_empty() {
        println!("   (no metrics available — non-Linux or /proc unreadable)");
        return;
    }
    let mut keys: Vec<_> = live_metrics.keys().collect();
    keys.sort();
    for key in keys {
        println!("   {:<24} = {:>8.2}", key, live_metrics[key]);
    }
}

fn default_thresholds() -> Vec<MetricThreshold> {
    vec![
        MetricThreshold {
            name: "cpu_percent".into(),
            operator: ThresholdOp::Gt,
            value: 80.0,
            consecutive: 3, // Fire after 3 consecutive violations
        },
        MetricThreshold {
            name: "memory_percent".into(),
            operator: ThresholdOp::Gt,
            value: 90.0,
            consecutive: 1, // Fire immediately
        },
        MetricThreshold {
            name: "disk_free_gb".into(),
            operator: ThresholdOp::Lt,
            value: 10.0,
            consecutive: 2,
        },
    ]
}

fn print_eval_results(results: &[metric_source::MetricEvalResult]) {
    for r in results {
        let status = if r.should_fire {
            "FIRE"
        } else if r.violated {
            "violated"
        } else {
            "ok"
        };
        println!(
            "    {:<18} = {:>5.1} ({} {:.1}) -> {}",
            r.name, r.current, r.operator, r.threshold, status
        );
    }
}

fn demo_live_evaluation(thresholds: &[MetricThreshold], live_metrics: &HashMap<String, f64>) {
    println!("\n3. Live Metrics vs Thresholds:");
    if live_metrics.is_empty() {
        println!("   (skipped — no live metrics)");
        return;
    }
    let mut tracker = ThresholdTracker::default();
    let results = metric_source::evaluate_metrics(thresholds, live_metrics, &mut tracker);
    print_eval_results(&results);
}

fn demo_simulated_readings(thresholds: &[MetricThreshold]) {
    let readings = [
        (
            "T=0",
            [
                ("cpu_percent", 75.0),
                ("memory_percent", 85.0),
                ("disk_free_gb", 15.0),
            ],
        ),
        (
            "T=1",
            [
                ("cpu_percent", 82.0),
                ("memory_percent", 88.0),
                ("disk_free_gb", 12.0),
            ],
        ),
        (
            "T=2",
            [
                ("cpu_percent", 85.0),
                ("memory_percent", 92.0),
                ("disk_free_gb", 8.0),
            ],
        ),
        (
            "T=3",
            [
                ("cpu_percent", 90.0),
                ("memory_percent", 75.0),
                ("disk_free_gb", 5.0),
            ],
        ),
        (
            "T=4",
            [
                ("cpu_percent", 70.0),
                ("memory_percent", 70.0),
                ("disk_free_gb", 20.0),
            ],
        ),
    ];
    let mut tracker = ThresholdTracker::default();
    println!("\n4. Simulated Evaluation Over Time:");
    for (label, metrics) in &readings {
        let values: HashMap<String, f64> =
            metrics.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        let results = metric_source::evaluate_metrics(thresholds, &values, &mut tracker);
        println!("\n  [{label}]");
        print_eval_results(&results);
    }
}

fn main() {
    println!("=== Metric Threshold Polling & Collection (FJ-3105) ===\n");

    let live_metrics = metric_collector::collect_system_metrics();
    print_live_metrics(&live_metrics);

    let thresholds = default_thresholds();
    println!("\n2. Threshold Definitions:");
    for t in &thresholds {
        println!(
            "  {} {} {} (consecutive: {})",
            t.name, t.operator, t.value, t.consecutive
        );
    }

    demo_live_evaluation(&thresholds, &live_metrics);
    demo_simulated_readings(&thresholds);

    println!("\nDone.");
}
