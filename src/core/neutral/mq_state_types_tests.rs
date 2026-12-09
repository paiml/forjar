use super::{MqEntryError as E, MqPriority as P, *};

fn good_entry(pr: u64, sha: &str) -> MqEntry {
    MqEntry {
        pr_number: pr,
        head_sha: sha.into(),
        priority: P::Normal,
        enqueued_seq: 1,
        pmat_ticket: Some("PMAT-1579".into()),
        receipt: Some(QuorumReceipt {
            reviewed_sha: sha.into(),
            lane_models: vec!["haiku".into(), "sonnet".into(), "opus".into()],
            author_model: "gemini-4-neon-high".into(),
            waived: false,
        }),
    }
}

#[test]
fn valid_pmat_and_hash_tickets_pass_and_invalid_tickets_are_rejected() {
    let pmat_ok = good_entry(1, "sha1");
    assert_eq!(validate_entry_gate(&pmat_ok), Ok(()));

    let mut hash_ok = good_entry(1, "sha1");
    hash_ok.pmat_ticket = Some(" #1579 ".into());
    assert_eq!(validate_entry_gate(&hash_ok), Ok(()));

    for missing in [None, Some(""), Some("   ")] {
        let mut e = good_entry(2, "sha2");
        e.pmat_ticket = missing.map(str::to_owned);
        let err = validate_entry_gate(&e).unwrap_err();
        assert_eq!(err, E::MissingPmatTicket(2));
        assert!(err.to_string().contains("missing Pmat-Ticket"));
    }

    for bad in ["PMAT-", "#", "PMAT-12a", "#12x", "GH-1579", "not-a-ticket"] {
        let mut e = good_entry(3, "sha3");
        e.pmat_ticket = Some(bad.into());
        let err = validate_entry_gate(&e).unwrap_err();
        assert_eq!(
            err,
            E::InvalidPmatTicket {
                pr: 3,
                ticket: bad.into()
            }
        );
        assert!(err.to_string().contains("invalid Pmat-Ticket"));
    }
}

#[test]
fn quorum_receipt_gate_rejects_every_violation() {
    let mut no_r = good_entry(10, "s10");
    no_r.receipt = None;
    let err = validate_entry_gate(&no_r).unwrap_err();
    assert_eq!(err, E::MissingReceipt(10));
    assert!(err.to_string().contains("missing prah-quorum receipt"));

    let mut waived = good_entry(11, "s11");
    waived.receipt.as_mut().expect("r").waived = true;
    let err = validate_entry_gate(&waived).unwrap_err();
    assert_eq!(err, E::WaivedReceipt(11));
    assert!(err.to_string().contains("waived quorum receipt"));

    let mut empty_author = good_entry(12, "s12");
    empty_author.receipt.as_mut().expect("r").author_model = "  ".into();
    let err = validate_entry_gate(&empty_author).unwrap_err();
    assert_eq!(err, E::EmptyAuthorModel(12));
    assert!(err.to_string().contains("missing author_model"));

    // Duplicate case/whitespace lanes and blank lane strings do not count toward >=3 lanes
    let mut dup_lanes = good_entry(13, "s13");
    dup_lanes.receipt.as_mut().expect("r").lane_models = vec![
        "opus".into(),
        " Opus ".into(),
        "OPUS".into(),
        "  ".into(),
        "haiku".into(),
    ];
    let err = validate_entry_gate(&dup_lanes).unwrap_err();
    assert_eq!(err, E::InsufficientLanes { pr: 13, lanes: 2 });
    assert!(err.to_string().contains("2 distinct quorum lanes"));

    // Author model excluded case- and whitespace-insensitively
    let mut self_rev = good_entry(14, "s14");
    self_rev.receipt.as_mut().expect("r").lane_models[0] = " GEMINI-4-NEON-HIGH ".into();
    let err = validate_entry_gate(&self_rev).unwrap_err();
    assert_eq!(
        err,
        E::AuthorModelInQuorum {
            pr: 14,
            model: "gemini-4-neon-high".into()
        }
    );
    assert!(err.to_string().contains("quorum includes author model"));

    // Stale receipt SHA and blank head SHA (even when matching reviewed_sha) rejected
    let mut stale = good_entry(15, "s15");
    stale.receipt.as_mut().expect("r").reviewed_sha = "s15-old".into();
    let err = validate_entry_gate(&stale).unwrap_err();
    assert_eq!(
        err,
        E::StaleReceiptSha {
            pr: 15,
            head: "s15".into(),
            reviewed: "s15-old".into()
        }
    );
    assert!(err.to_string().contains("receipt SHA s15-old != head s15"));

    for blank in ["", "   "] {
        let e = good_entry(16, blank);
        let err = validate_entry_gate(&e).unwrap_err();
        assert_eq!(
            err,
            E::StaleReceiptSha {
                pr: 16,
                head: blank.into(),
                reviewed: blank.into()
            }
        );
    }
}

#[test]
fn priority_ordering_display_and_event_serde_roundtrip() {
    assert!(P::Hotfix < P::Normal);
    assert_eq!(serde_json::to_string(&P::Hotfix).unwrap(), "\"hotfix\"");
    assert_eq!(serde_json::to_string(&P::Normal).unwrap(), "\"normal\"");

    let stale_head = E::StaleHeadSha {
        pr: 7,
        submitted: "old".into(),
        latest: "new".into(),
    };
    assert!(stale_head
        .to_string()
        .contains("submitted head old != latest new"));
    let full = E::QueueFull { pr: 8, max: 1024 };
    assert!(full.to_string().contains("capacity (1024)"));
    assert_eq!(
        E::TooManyHotfixActors { count: 65, max: 64 }.to_string(),
        "hotfix actor list has 65 entries (max 64)"
    );
    assert_eq!(
        E::SequenceExhausted.to_string(),
        "merge queue sequence counter exhausted"
    );
    assert_eq!(
        E::EmptyHeadSha(8).to_string(),
        "PR #8 authoritative head SHA must be non-empty"
    );
    assert_eq!(
        E::PrClosed(9).to_string(),
        "PR #9 is closed; explicit ReopenPr required if reopened"
    );
    assert_eq!(
        E::PrNotClosed(9).to_string(),
        "PR #9 is not closed; use ReconcileHead for open PRs"
    );
    assert_eq!(
        E::ReconcileRequired(10).to_string(),
        "PR #10 head lineage diverged; authoritative ReconcileHead required"
    );

    let events = vec![
        MqEvent::Enqueue {
            entry: good_entry(1, "s1"),
            requested_hotfix_by: Some("arbiter-cop".into()),
        },
        MqEvent::Synchronize {
            pr_number: 1,
            before_sha: Some("s0".into()),
            new_head_sha: "s1".into(),
        },
        MqEvent::ReconcileHead {
            pr_number: 1,
            authoritative_head_sha: "s1".into(),
        },
        MqEvent::ReopenPr {
            pr_number: 1,
            authoritative_head_sha: "s2".into(),
        },
        MqEvent::Eject { pr_number: 1 },
        MqEvent::PrClosed { pr_number: 1 },
        MqEvent::BasePushed {
            new_base_sha: "base1".into(),
        },
    ];
    let json = serde_json::to_string(&events).expect("ser");
    let back: Vec<MqEvent> = serde_json::from_str(&json).expect("de");
    assert_eq!(back, events);
}

#[test]
fn nested_unknown_fields_and_snapshot_scalar_boundaries_are_enforced() {
    use crate::core::neutral::mq_state::MergeQueueState;

    // Unknown field on MqEntry and QuorumReceipt fails closed standalone
    let mut entry_val = serde_json::to_value(good_entry(1, "s1")).expect("entry-val");
    entry_val["bogus_entry_field"] = serde_json::json!(1);
    assert!(serde_json::from_value::<MqEntry>(entry_val)
        .unwrap_err()
        .to_string()
        .contains("bogus_entry_field"));

    let mut rcpt_val =
        serde_json::to_value(good_entry(1, "s1").receipt.expect("receipt")).expect("rcpt-val");
    rcpt_val["bogus_receipt_field"] = serde_json::json!(true);
    assert!(serde_json::from_value::<QuorumReceipt>(rcpt_val)
        .unwrap_err()
        .to_string()
        .contains("bogus_receipt_field"));

    // Unknown nested fields inside a MergeQueueState snapshot also fail closed
    let mut mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).expect("mq");
    mq.apply_event(MqEvent::Enqueue {
        entry: good_entry(10, "sha-10"),
        requested_hotfix_by: None,
    })
    .expect("enq");
    let snap = serde_json::to_value(&mq).expect("snap-val");

    let mut bad_entry_snap = snap.clone();
    bad_entry_snap["entries"]["10"]["extra_entry_key"] = serde_json::json!("x");
    assert!(serde_json::from_value::<MergeQueueState>(bad_entry_snap)
        .unwrap_err()
        .to_string()
        .contains("extra_entry_key"));

    let mut bad_rcpt_snap = snap;
    bad_rcpt_snap["entries"]["10"]["receipt"]["extra_rcpt_key"] = serde_json::json!("y");
    assert!(serde_json::from_value::<MergeQueueState>(bad_rcpt_snap)
        .unwrap_err()
        .to_string()
        .contains("extra_rcpt_key"));

    // Accepted scalar boundaries: next_seq == 1 (empty entries) and batch_epoch == u64::MAX - 1
    let empty_mq = MergeQueueState::new("paiml/forjar", "base0", &["arbiter-cop"]).expect("empty");
    let mut boundary = serde_json::to_value(&empty_mq).expect("empty-val");
    assert_eq!(boundary["next_seq"], serde_json::json!(1));
    boundary["batch_epoch"] = serde_json::json!(u64::MAX - 1);
    let loaded: MergeQueueState = serde_json::from_value(boundary).expect("boundary-ok");
    assert_eq!(loaded.batch_epoch(), u64::MAX - 1);
    assert!(loaded.ordered_queue().is_empty());
}

#[test]
fn mq_event_variants_round_trip_and_reject_unknown_fields() {
    let events = [
        MqEvent::Enqueue {
            entry: good_entry(7, "aaa"),
            requested_hotfix_by: Some("arbiter-cop".into()),
        },
        MqEvent::Synchronize {
            pr_number: 7,
            before_sha: Some("aaa".into()),
            new_head_sha: "bbb".into(),
        },
        MqEvent::ReconcileHead {
            pr_number: 7,
            authoritative_head_sha: "bbb".into(),
        },
        MqEvent::ReopenPr {
            pr_number: 7,
            authoritative_head_sha: "bbb".into(),
        },
        MqEvent::Eject { pr_number: 7 },
        MqEvent::PrClosed { pr_number: 7 },
        MqEvent::BasePushed {
            new_base_sha: "ccc".into(),
        },
    ];
    for ev in &events {
        let val = serde_json::to_value(ev).expect("serialize");
        assert_eq!(
            serde_json::from_value::<MqEvent>(val.clone()).expect("rt"),
            *ev
        );
        let variant = val.as_object().unwrap().keys().next().unwrap().clone();
        let mut bad = val;
        bad[variant.as_str()]["extra_event_key"] = serde_json::json!(true);
        let err = serde_json::from_value::<MqEvent>(bad).unwrap_err();
        assert!(
            err.to_string().contains("extra_event_key"),
            "{variant}: {err}"
        );
    }
}
