use super::*;

fn approx(actual: f64, expected: f64, tol: f64, label: &str) {
    assert!(
        (actual - expected).abs() <= tol,
        "{label}: actual={actual}, expected={expected} (tol={tol})"
    );
}

#[test]
fn spec_section_8_2_reference_table_matches_exact_arithmetic() {
    struct Row {
        b: u32,
        d: u32,
        bisect: BisectMode,
        p_green: f64,
        time_min: f64,
        merges_hr: f64,
        runs_per_merge: f64,
        meets: bool,
    }
    let rows = [
        Row {
            b: 1,
            d: 1,
            bisect: BisectMode::Binary,
            p_green: 0.95,
            time_min: 15.0,
            merges_hr: 3.8,
            runs_per_merge: 1.0 / 0.95,
            meets: false,
        },
        Row {
            b: 1,
            d: 1,
            bisect: BisectMode::ParallelPrefix,
            p_green: 0.95,
            time_min: 15.0,
            merges_hr: 3.8,
            runs_per_merge: 1.0 / 0.95,
            meets: false,
        },
        Row {
            b: 5,
            d: 1,
            bisect: BisectMode::Binary,
            p_green: 0.774,
            time_min: 25.2,
            merges_hr: 11.3,
            runs_per_merge: 0.35,
            meets: false,
        },
        Row {
            b: 8,
            d: 1,
            bisect: BisectMode::Binary,
            p_green: 0.663,
            time_min: 30.15,
            merges_hr: 15.1,
            runs_per_merge: 0.26,
            meets: false,
        },
        Row {
            b: 10,
            d: 1,
            bisect: BisectMode::Binary,
            p_green: 0.599,
            time_min: 39.1,
            merges_hr: 14.6,
            runs_per_merge: 0.27,
            meets: false,
        },
        Row {
            b: 8,
            d: 1,
            bisect: BisectMode::ParallelPrefix,
            p_green: 0.663,
            time_min: 20.05,
            merges_hr: 22.7,
            runs_per_merge: 0.44,
            meets: true,
        },
        Row {
            b: 8,
            d: 2,
            bisect: BisectMode::Binary,
            p_green: 0.663,
            time_min: 30.15,
            merges_hr: 30.25,
            runs_per_merge: 0.26,
            meets: true,
        },
    ];
    for r in &rows {
        let est = estimate_throughput(ThroughputParams {
            wall_time_min: 15.0,
            failure_rate: 0.05,
            batch_size: r.b,
            speculation_depth: r.d,
            bisect: r.bisect,
        })
        .expect("valid params");
        approx(est.p_batch_green, r.p_green, 0.002, "p_batch_green");
        approx(est.time_per_batch_min, r.time_min, 0.1, "time_per_batch");
        approx(
            est.merges_per_hour_upper_bound,
            r.merges_hr,
            0.1,
            "merges_per_hour",
        );
        approx(est.ci_runs_per_merge, r.runs_per_merge, 0.01, "runs/merge");
        assert_eq!(est.meets_target, r.meets);
    }

    // §8.2 reading: at T = 10 min, b = 8 binary bisect reaches ~22.7/hr; at f = 0.0 zero bisect
    let fast = estimate_throughput(ThroughputParams {
        wall_time_min: 10.0,
        failure_rate: 0.05,
        batch_size: 8,
        speculation_depth: 1,
        bisect: BisectMode::Binary,
    })
    .expect("fast");
    approx(fast.merges_per_hour_upper_bound, 22.7, 0.1, "T=10 binary");
    assert!(fast.meets_target);

    let clean = estimate_throughput(ThroughputParams {
        wall_time_min: 15.0,
        failure_rate: 0.0,
        batch_size: 4,
        speculation_depth: 1,
        bisect: BisectMode::Binary,
    })
    .expect("f=0");
    approx(clean.p_batch_green, 1.0, 1e-12, "f=0 p_green");
    approx(clean.time_per_batch_min, 15.0, 1e-12, "f=0 time");
    approx(clean.ci_runs_per_merge, 0.25, 1e-12, "f=0 runs/merge");
    assert_eq!(ceil_log2(4), 2);
    assert_eq!(ceil_log2(5), 3);
    assert_eq!(ceil_log2(16), 4);
    assert_eq!(
        serde_json::to_string(&BisectMode::ParallelPrefix).unwrap(),
        "\"parallel_prefix\""
    );
    assert_eq!(
        serde_json::to_string(&BisectMode::Binary).unwrap(),
        "\"binary\""
    );
}

#[test]
fn measure_repo_ci_metrics_computes_percentiles_and_feeds_model() {
    // Pass durations in reversed (unsorted) order so sorting is strictly exercised
    let mut samples = Vec::new();
    for i in (0..20u64).rev() {
        samples.push(CiRunSample {
            duration_secs: 600 + i * 30,
            passed: i != 7,
        });
    }
    let m = measure_repo_ci_metrics(" paiml/forjar ", &samples).expect("metrics");
    assert_eq!(m.repo, "paiml/forjar");
    assert_eq!(m.sample_count, 20);
    assert_eq!(m.failed_count, 1);
    approx(m.failure_rate, 0.05, 1e-12, "failure_rate");
    // Mean of 600 + 30*(0..19) = 600 + 285 = 885s = 14.75 min
    approx(m.mean_wall_min, 14.75, 1e-12, "mean_wall_min");
    // p50 rank 10 -> index 9 -> 600 + 270 = 870s = 14.5 min
    approx(m.p50_wall_min, 14.5, 1e-12, "p50_wall_min");
    // p95 rank 19 -> index 18 -> 600 + 540 = 1140s = 19.0 min
    approx(m.p95_wall_min, 19.0, 1e-12, "p95_wall_min");

    let est = estimate_throughput(ThroughputParams {
        wall_time_min: m.mean_wall_min,
        failure_rate: m.failure_rate,
        batch_size: 8,
        speculation_depth: 1,
        bisect: BisectMode::ParallelPrefix,
    })
    .expect("est");
    assert!(est.meets_target);
}

#[test]
fn invalid_inputs_fail_closed_with_typed_errors_and_display() {
    let ok_sample = CiRunSample {
        duration_secs: 60,
        passed: true,
    };
    let e_repo = measure_repo_ci_metrics("   ", std::slice::from_ref(&ok_sample)).unwrap_err();
    assert_eq!(e_repo, ThroughputError::BlankRepo);
    assert!(e_repo.to_string().contains("blank"));

    let e_empty = measure_repo_ci_metrics("paiml/forjar", &[]).unwrap_err();
    assert_eq!(e_empty, ThroughputError::EmptySamples);
    assert!(e_empty.to_string().contains("at least one"));

    let e_zero = measure_repo_ci_metrics(
        "paiml/forjar",
        &[
            ok_sample,
            CiRunSample {
                duration_secs: 0,
                passed: false,
            },
        ],
    )
    .unwrap_err();
    assert_eq!(e_zero, ThroughputError::ZeroDurationSample { index: 1 });
    assert!(e_zero.to_string().contains("index 1"));

    let base = ThroughputParams {
        wall_time_min: 15.0,
        failure_rate: 0.05,
        batch_size: 8,
        speculation_depth: 2,
        bisect: BisectMode::ParallelPrefix,
    };
    for bad_t in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let e = estimate_throughput(ThroughputParams {
            wall_time_min: bad_t,
            ..base
        })
        .unwrap_err();
        assert!(matches!(e, ThroughputError::InvalidWallTime(_)));
        assert!(e.to_string().contains("wall_time_min"));
    }
    for bad_f in [-0.01, 1.0, 1.5, f64::NAN] {
        let e = estimate_throughput(ThroughputParams {
            failure_rate: bad_f,
            ..base
        })
        .unwrap_err();
        assert!(matches!(e, ThroughputError::InvalidFailureRate(_)));
        assert!(e.to_string().contains("failure_rate"));
    }
    for bad_b in [0, MAX_BATCH_SIZE + 1] {
        let e = estimate_throughput(ThroughputParams {
            batch_size: bad_b,
            ..base
        })
        .unwrap_err();
        assert_eq!(e, ThroughputError::InvalidBatchSize(bad_b));
        assert!(e.to_string().contains("batch_size"));
    }
    for bad_d in [0, MAX_SPECULATION_DEPTH + 1] {
        let e = estimate_throughput(ThroughputParams {
            speculation_depth: bad_d,
            ..base
        })
        .unwrap_err();
        assert_eq!(e, ThroughputError::InvalidSpeculationDepth(bad_d));
        assert!(e.to_string().contains("speculation_depth"));
    }
}
