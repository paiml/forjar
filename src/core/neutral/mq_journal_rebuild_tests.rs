use super::*;

fn build_model() -> ModelGitHub {
    let mut gh = ModelGitHub::new("tok-merge").expect("gh");
    gh.init_repo("paiml/forjar", "main", "base0").expect("init");
    let c1 = gh.create_commit("paiml/forjar", "base0", "p1").expect("c1");
    let c2 = gh.create_commit("paiml/forjar", "base0", "p2").expect("c2");
    let c3 = gh.create_commit("paiml/forjar", "base0", "p3").expect("c3");
    let c4 = gh.create_commit("paiml/forjar", "base0", "p4").expect("c4");
    let p1 = gh
        .open_pr("paiml/forjar", "P1", &c1, "main", Some("  PMAT-1579  "))
        .expect("p1");
    let p2 = gh
        .open_pr("paiml/forjar", "P2", &c2, "main", Some("PMAT-1579"))
        .expect("p2");
    let p3 = gh
        .open_pr("paiml/forjar", "P3", &c3, "main", Some("PMAT-1579"))
        .expect("p3");
    let p4 = gh
        .open_pr("paiml/forjar", "P4 blank", &c4, "main", Some("   "))
        .expect("p4");
    // P5: open with no ticket (None) and queued (must be excluded)
    let p5 = gh
        .open_pr("paiml/forjar", "P5 no-ticket", &c4, "main", None)
        .expect("p5");
    // P6: open with merge-queue + ticket targeting non-main branch "dev" (must be excluded)
    gh.create_branch("tok-merge", "paiml/forjar", "dev", "base0")
        .expect("dev");
    let p6 = gh
        .open_pr("paiml/forjar", "P6 dev", &c4, "dev", Some("PMAT-1579"))
        .expect("p6");
    gh.add_label("paiml/forjar", p6, QUEUE_LABEL, "dev")
        .expect("l6");
    // P7: open targeting main with valid ticket but WITHOUT merge-queue label (must be excluded)
    let p7 = gh
        .open_pr(
            "paiml/forjar",
            "P7 unqueued",
            &c4,
            "main",
            Some("PMAT-1579"),
        )
        .expect("p7");
    gh.add_label("paiml/forjar", p7, "docs", "dev").expect("l7");
    // Second repo emits allow-listed hotfix on the SAME PR number BEFORE forjar's Rogue-Bot
    // event: with first-labeler-wins, deleting `ev.repo != repo` lets paiml/other's
    // arbiter-cop win hotfix_requesters[p1] and flip paiml/forjar PR #1 to hotfix=true!
    gh.init_repo("paiml/other", "main", "other0")
        .expect("other");
    let oc1 = gh
        .create_commit("paiml/other", "other0", "op1")
        .expect("oc1");
    let op1 = gh
        .open_pr("paiml/other", "OP1", &oc1, "main", Some("PMAT-1579"))
        .expect("op1");
    assert_eq!(op1, p1);
    gh.add_label("paiml/other", op1, HOTFIX_LABEL, "arbiter-cop")
        .expect("oh1");
    gh.add_label("paiml/forjar", p2, QUEUE_LABEL, "dev")
        .expect("l2");
    gh.add_label("paiml/forjar", p1, QUEUE_LABEL, "dev")
        .expect("l1");
    gh.add_label("paiml/forjar", p1, HOTFIX_LABEL, " Rogue-Bot ")
        .expect("h1");
    // Duplicate add_label on ModelGitHub is a no-op (asserted by unchanged event count)
    let ev_before_dup = gh.events().len();
    gh.add_label("paiml/forjar", p1, HOTFIX_LABEL, "arbiter-cop")
        .expect("dup-h1");
    gh.add_label("paiml/forjar", p2, QUEUE_LABEL, "dev")
        .expect("dup-l2");
    assert_eq!(gh.events().len(), ev_before_dup);
    gh.add_label("paiml/forjar", p3, QUEUE_LABEL, "Arbiter-Cop")
        .expect("l3");
    gh.add_label("paiml/forjar", p3, HOTFIX_LABEL, " Arbiter-Cop ")
        .expect("h3");
    gh.add_label("paiml/forjar", p4, QUEUE_LABEL, "dev")
        .expect("l4");
    gh.add_label("paiml/forjar", p5, QUEUE_LABEL, "dev")
        .expect("l5");
    gh
}

#[test]
fn deleted_corrupt_bad_digest_and_resealed_forgeries_rebuild_identically() {
    let gh = build_model();
    let actors = &[" ARBITER-COP ", "noahgift", "   "];
    let expected = rebuild_from_model_github(&gh, "paiml/forjar", "main", actors).expect("rb");
    let order: Vec<(u64, bool)> = expected
        .entries
        .iter()
        .map(|e| (e.pr_number, e.hotfix))
        .collect();
    assert_eq!(order, vec![(3, true), (2, false), (1, false)]);
    // Padded pmat_ticket on PR #1 is stored trimmed; blank (P4), None (P5), dev (P6), and
    // unqueued main PR with valid ticket (P7) are excluded
    assert_eq!(
        expected
            .entries
            .iter()
            .find(|e| e.pr_number == 1)
            .expect("p1")
            .pmat_ticket,
        "PMAT-1579"
    );
    assert!(!expected
        .entries
        .iter()
        .any(|e| matches!(e.pr_number, 4..=7)));
    assert_eq!(expected.hotfix_denials, vec![(1, "rogue-bot".into())]);

    let sealed = JournalEnvelope::seal(expected.clone());
    assert!(sealed.verify());
    let raw_good = serde_json::to_string(&sealed).expect("ser");
    let (loaded, src) =
        load_or_rebuild_journal(Some(&raw_good), &gh, "paiml/forjar", "main", actors).expect("ok");
    assert_eq!((src, loaded), (RebuildSource::Journal, expected.clone()));

    for (raw, want) in [(None, "missing"), (Some("{bad json"), "corrupt")] {
        let (q, s) = load_or_rebuild_journal(raw, &gh, "paiml/forjar", "main", actors).expect("rb");
        assert_eq!(q, expected);
        assert!(
            matches!(s, RebuildSource::RebuiltFromGitHub { ref reason } if reason.contains(want))
        );
    }
    let mut bad_sig = sealed;
    bad_sig.blake3_hex = "0000".into();
    assert!(!bad_sig.verify());
    let raw_bad_sig = serde_json::to_string(&bad_sig).expect("ser");
    let (q, s) = load_or_rebuild_journal(Some(&raw_bad_sig), &gh, "paiml/forjar", "main", actors)
        .expect("sig");
    assert_eq!(q, expected);
    assert!(
        matches!(s, RebuildSource::RebuiltFromGitHub { ref reason } if reason.contains("digest"))
    );

    // Edited + resealed N22 forgery rejected
    let mut forged_q = expected.clone();
    forged_q.entries[2].hotfix = true;
    let raw_forged = serde_json::to_string(&JournalEnvelope::seal(forged_q)).expect("s");
    let (q_f, s_f) =
        load_or_rebuild_journal(Some(&raw_forged), &gh, "paiml/forjar", "main", actors).expect("f");
    assert_eq!(q_f, expected);
    assert!(
        matches!(s_f, RebuildSource::RebuiltFromGitHub { ref reason } if reason.contains("diverge"))
    );

    // Allow-list removal invalidates journal and records arbiter-cop denial
    let (q_rev, s_rev) =
        load_or_rebuild_journal(Some(&raw_good), &gh, "paiml/forjar", "main", &["noahgift"])
            .expect("rev");
    assert!(
        matches!(s_rev, RebuildSource::RebuiltFromGitHub { ref reason } if reason.contains("diverge"))
    );
    assert!(q_rev.hotfix_denials.contains(&(3, "arbiter-cop".into())));
}

#[test]
fn base_move_unlabel_relabel_blank_actor_and_error_diagnostics() {
    let mut gh = build_model();
    let actors = &["arbiter-cop", "  "];
    let base_q = rebuild_from_model_github(&gh, "paiml/forjar", "main", actors).expect("rb");
    let raw = serde_json::to_string(&JournalEnvelope::seal(base_q)).expect("j");
    let (_, s0) =
        load_or_rebuild_journal(Some(&raw), &gh, "paiml/forjar", "main", actors).expect("ok");
    assert_eq!(s0, RebuildSource::Journal);
    let b1 = gh
        .create_commit("paiml/forjar", "base0", "land")
        .expect("b1");
    gh.fast_forward_ref("tok-merge", "paiml/forjar", "main", "base0", &b1)
        .expect("ff");
    let (q1, s1) =
        load_or_rebuild_journal(Some(&raw), &gh, "paiml/forjar", "main", actors).expect("mv");
    assert_eq!(q1.base_sha, b1);
    assert!(
        matches!(s1, RebuildSource::RebuiltFromGitHub { ref reason } if reason.contains("base_sha"))
    );

    // Unlabel -> relabel moves PR #2 to back; removing absent label emits no event
    let ev_before = gh.events().len();
    gh.remove_label("paiml/forjar", 2, "nonexistent", "dev")
        .expect("noop");
    assert_eq!(gh.events().len(), ev_before);
    gh.remove_label("paiml/forjar", 2, QUEUE_LABEL, "dev")
        .expect("unlabel");
    gh.add_label("paiml/forjar", 2, QUEUE_LABEL, "dev")
        .expect("relabel");
    // Blank hotfix actor cannot match blank entry in hotfix_actors allowlist
    gh.remove_label("paiml/forjar", 3, HOTFIX_LABEL, "arbiter-cop")
        .expect("unhotfix");
    gh.add_label("paiml/forjar", 3, HOTFIX_LABEL, "   ")
        .expect("blank-hotfix");
    let after_blank =
        rebuild_from_model_github(&gh, "paiml/forjar", "main", actors).expect("after-blank");
    assert!(
        !after_blank
            .entries
            .iter()
            .find(|e| e.pr_number == 3)
            .expect("p3")
            .hotfix
    );
    assert!(after_blank
        .hotfix_denials
        .contains(&(3, "<unknown>".into())));

    // Re-add hotfix by rogue-2 -> denied with normalized actor
    gh.remove_label("paiml/forjar", 3, HOTFIX_LABEL, "arbiter-cop")
        .expect("unhotfix2");
    gh.add_label("paiml/forjar", 3, HOTFIX_LABEL, "Rogue-2")
        .expect("rehotfix");
    let after = rebuild_from_model_github(&gh, "paiml/forjar", "main", actors).expect("after");
    assert!(after.hotfix_denials.contains(&(3, "rogue-2".into())));
    assert_eq!(
        after
            .entries
            .iter()
            .map(|e| e.pr_number)
            .collect::<Vec<_>>(),
        vec![1, 3, 2]
    );

    // Closing a PR removes it from list_open_prs and rebuilt queue
    gh.close_pr("paiml/forjar", 2).expect("close-p2");
    assert!(matches!(
        gh.remove_label("paiml/forjar", 2, QUEUE_LABEL, "dev"),
        Err(ModelGitHubError::PrNotOpen { pr: 2, .. })
    ));
    let after_close =
        rebuild_from_model_github(&gh, "paiml/forjar", "main", actors).expect("after-close");
    assert_eq!(
        after_close
            .entries
            .iter()
            .map(|e| e.pr_number)
            .collect::<Vec<_>>(),
        vec![1, 3]
    );

    // list_open_prs ascending PR-number order and RepoNotFound on missing repo
    let open_nums: Vec<u64> = gh
        .list_open_prs("paiml/forjar")
        .expect("list")
        .iter()
        .map(|p| p.number)
        .collect();
    assert_eq!(open_nums, vec![1, 3, 4, 5, 6, 7]);
    assert_eq!(
        gh.list_open_prs("paiml/missing").unwrap_err(),
        ModelGitHubError::RepoNotFound("paiml/missing".into())
    );
    assert_eq!(
        gh.remove_label("paiml/missing", 1, QUEUE_LABEL, "dev")
            .unwrap_err(),
        ModelGitHubError::RepoNotFound("paiml/missing".into())
    );

    // Direct verification of pull_request.unlabeled cleanup in index_label_events
    gh.remove_label("paiml/forjar", 3, HOTFIX_LABEL, "arbiter-cop")
        .expect("unhotfix-final");
    gh.remove_label("paiml/forjar", 3, QUEUE_LABEL, "dev")
        .expect("unqueue-final");
    let (q_seqs, hf_reqs) = index_label_events(&gh, "paiml/forjar");
    assert!(!q_seqs.contains_key(&3));
    assert!(!hf_reqs.contains_key(&3));

    // Unlogged PRs default to labeled_seq = u64::MAX and sort after logged PRs, tied by pr_number
    let mut seq_map = BTreeMap::new();
    seq_map.insert(20, 5);
    assert_eq!(labeled_seq_for(&seq_map, 20), 5);
    assert_eq!(labeled_seq_for(&seq_map, 10), u64::MAX);
    assert_eq!(labeled_seq_for(&seq_map, 3), u64::MAX);
    let mut mixed = vec![
        RebuiltEntry {
            pr_number: 10,
            head_sha: "s10".into(),
            hotfix: false,
            labeled_seq: labeled_seq_for(&seq_map, 10),
            pmat_ticket: "PMAT-1579".into(),
        },
        RebuiltEntry {
            pr_number: 3,
            head_sha: "s3".into(),
            hotfix: false,
            labeled_seq: labeled_seq_for(&seq_map, 3),
            pmat_ticket: "PMAT-1579".into(),
        },
        RebuiltEntry {
            pr_number: 20,
            head_sha: "s20".into(),
            hotfix: false,
            labeled_seq: labeled_seq_for(&seq_map, 20),
            pmat_ticket: "PMAT-1579".into(),
        },
    ];
    sort_rebuilt_entries(&mut mixed);
    let sorted_prs: Vec<u64> = mixed.iter().map(|e| e.pr_number).collect();
    assert_eq!(sorted_prs, vec![20, 3, 10]);

    // Direct unit test of index_label_event_slice: injected duplicate labeled events keep
    // first labeler/seq, malformed/non-queue subjects are ignored, and resolve_hotfix(None)
    // records "<unknown>" denial
    let synth = vec![
        ModelEvent {
            seq: 1,
            repo: "paiml/forjar".into(),
            kind: "pull_request.labeled".into(),
            actor: "dev".into(),
            subject: "#1:merge-queue".into(),
        },
        ModelEvent {
            seq: 2,
            repo: "paiml/forjar".into(),
            kind: "pull_request.labeled".into(),
            actor: "late-dev".into(),
            subject: "#1:merge-queue".into(),
        },
        ModelEvent {
            seq: 3,
            repo: "paiml/forjar".into(),
            kind: "pull_request.labeled".into(),
            actor: "rogue".into(),
            subject: "#1:hotfix".into(),
        },
        ModelEvent {
            seq: 4,
            repo: "paiml/forjar".into(),
            kind: "pull_request.labeled".into(),
            actor: "arbiter-cop".into(),
            subject: "#1:hotfix".into(),
        },
        ModelEvent {
            seq: 5,
            repo: "paiml/forjar".into(),
            kind: "pull_request.labeled".into(),
            actor: "dev".into(),
            subject: "#1:other-label".into(),
        },
        ModelEvent {
            seq: 6,
            repo: "paiml/forjar".into(),
            kind: "pull_request.labeled".into(),
            actor: "dev".into(),
            subject: "#notnum:hotfix".into(),
        },
        ModelEvent {
            seq: 7,
            repo: "paiml/forjar".into(),
            kind: "pull_request.labeled".into(),
            actor: "dev".into(),
            subject: "no-hash".into(),
        },
    ];
    let (s_seqs, s_hf) = index_label_event_slice(&synth, "paiml/forjar");
    assert_eq!(s_seqs.get(&1), Some(&1));
    assert_eq!(s_hf.get(&1).map(String::as_str), Some("rogue"));
    let allowed_set: BTreeSet<String> = ["arbiter-cop".to_owned()].into_iter().collect();
    let mut none_denials = Vec::new();
    assert!(!resolve_hotfix(
        99,
        true,
        None,
        &allowed_set,
        &mut none_denials
    ));
    assert_eq!(none_denials, vec![(99, "<unknown>".to_owned())]);

    assert!(matches!(
        rebuild_from_model_github(&gh, "paiml/missing", "main", actors),
        Err(RebuildError::GitHub(ModelGitHubError::RepoNotFound(_)))
    ));
    let gh_err = RebuildError::GitHub(ModelGitHubError::RepoNotFound("paiml/missing".into()));
    assert_eq!(
        gh_err.to_string(),
        "github model error during rebuild: repo 'paiml/missing' not found"
    );
}

#[test]
fn seal_digest_is_sensitive_to_every_queue_field() {
    let gh = build_model();
    let actors = &["arbiter-cop"];
    let base = rebuild_from_model_github(&gh, "paiml/forjar", "main", actors).expect("rb");
    let sealed = JournalEnvelope::seal(base.clone());
    assert!(sealed.verify());

    struct FieldMut(&'static str, fn(&mut RebuiltQueue));
    let mutations = [
        FieldMut("repo", |q| q.repo.push('x')),
        FieldMut("base_ref", |q| q.base_ref.push('x')),
        FieldMut("base_sha", |q| q.base_sha.push('x')),
        FieldMut("entries_len", |q| {
            q.entries.pop();
        }),
        FieldMut("pr_number", |q| q.entries[0].pr_number += 1),
        FieldMut("head_sha", |q| q.entries[0].head_sha.push('x')),
        FieldMut("hotfix", |q| q.entries[0].hotfix = !q.entries[0].hotfix),
        FieldMut("labeled_seq", |q| q.entries[0].labeled_seq += 1),
        FieldMut("pmat_ticket", |q| q.entries[0].pmat_ticket.push('0')),
        FieldMut("denials_len", |q| {
            q.hotfix_denials.pop();
        }),
        FieldMut("denial_pr", |q| q.hotfix_denials[0].0 += 1),
        FieldMut("denial_actor", |q| q.hotfix_denials[0].1.push('x')),
    ];
    for FieldMut(field, mutate) in &mutations {
        let mut tampered = sealed.clone();
        mutate(&mut tampered.queue);
        assert!(
            !tampered.verify(),
            "mutating '{field}' without resealing must fail verify()"
        );
        let raw = serde_json::to_string(&tampered).expect("ser");
        let (rebuilt, src) =
            load_or_rebuild_journal(Some(&raw), &gh, "paiml/forjar", "main", actors).expect("rb");
        assert_eq!(rebuilt, base);
        assert!(
            matches!(src, RebuildSource::RebuiltFromGitHub { ref reason } if reason.contains("digest")),
            "mutating '{field}' must trigger digest mismatch, got {src:?}"
        );
    }
    // Length-prefix collision guard: moving a byte across adjacent string boundary changes digest
    let mut boundary_a = base.clone();
    boundary_a.repo = "ab".into();
    boundary_a.base_ref = "c".into();
    let mut boundary_b = base;
    boundary_b.repo = "a".into();
    boundary_b.base_ref = "bc".into();
    assert_ne!(
        JournalEnvelope::seal(boundary_a).blake3_hex,
        JournalEnvelope::seal(boundary_b).blake3_hex
    );
}

#[test]
fn unknown_fields_at_envelope_queue_and_entry_levels_force_github_rebuild() {
    let actors = &["arbiter-cop"];
    let gh = build_model();
    let base = rebuild_from_model_github(&gh, "paiml/forjar", "main", actors).expect("rb");
    let sealed = JournalEnvelope::seal(base.clone());
    let snap = serde_json::to_value(&sealed).expect("to-value");

    // Envelope-level unknown field
    let mut env_bad = snap.clone();
    env_bad["bogus_env"] = serde_json::json!(1);

    // Queue-level unknown field
    let mut queue_bad = snap.clone();
    queue_bad["queue"]["bogus_queue"] = serde_json::json!(true);

    // Entry-level unknown field
    let mut entry_bad = snap;
    entry_bad["queue"]["entries"][0]["bogus_entry"] = serde_json::json!("x");

    for (val, field) in [
        (env_bad, "bogus_env"),
        (queue_bad, "bogus_queue"),
        (entry_bad, "bogus_entry"),
    ] {
        let raw = serde_json::to_string(&val).expect("ser");
        assert!(
            serde_json::from_str::<JournalEnvelope>(&raw)
                .unwrap_err()
                .to_string()
                .contains(field),
            "serde must reject unknown field '{field}'"
        );
        let (rebuilt, src) =
            load_or_rebuild_journal(Some(&raw), &gh, "paiml/forjar", "main", actors).expect("load");
        assert_eq!(rebuilt, base);
        assert_eq!(
            src,
            RebuildSource::RebuiltFromGitHub {
                reason: "journal corrupt JSON".into(),
            }
        );
    }
}
