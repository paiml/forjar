//! Unit tests for pure FS-0451 / DEVOPS-001 review receipt evaluation.

use super::receipts::{
    evaluate_receipts, is_neon_lane, is_trusted_poster, is_valid_sha40, parse_receipt,
};
use super::types::{BotComment, CheckState, PrSnapshot, QueuePolicy, TrustedPoster, Verdict};

const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn policy_with_bots() -> QueuePolicy {
    QueuePolicy {
        trusted_posters: vec![
            TrustedPoster {
                login: "review-bot-a".into(),
                id: 1001,
                is_bot: true,
            },
            TrustedPoster {
                login: "review-bot-b".into(),
                id: 1002,
                is_bot: true,
            },
            TrustedPoster {
                login: "neon-bot".into(),
                id: 1003,
                is_bot: true,
            },
        ],
        ..QueuePolicy::default()
    }
}

fn bot_comment(login: &str, id: u64, ts: u64, body: &str) -> BotComment {
    BotComment {
        author_login: login.into(),
        author_id: id,
        is_bot: true,
        created_at_epoch: ts,
        body: body.into(),
    }
}

fn receipt_body(lane: &str, head: &str, verdict: &str) -> String {
    format!("LANE: {lane}\nHEAD: {head}\nVERDICT: {verdict}\n")
}

fn base_pr(comments: Vec<BotComment>) -> PrSnapshot {
    PrSnapshot {
        number: 42,
        head_sha: SHA_A.into(),
        base_ref: "main".into(),
        draft: false,
        mergeable: true,
        behind_base: false,
        checks: CheckState::Green,
        armed: false,
        gate_path: false,
        authoring_lanes: vec!["author-lane".into()],
        comments,
        hold: false,
        main_red_fix: false,
        created_at_epoch: 1_000,
    }
}

#[test]
fn sha40_validation_requires_exact_40_hex() {
    assert!(is_valid_sha40(SHA_A));
    assert!(is_valid_sha40("0123456789abcdefABCDEF0123456789abcdef01"));
    assert!(!is_valid_sha40("aaaaaaa"));
    assert!(!is_valid_sha40(&format!("{SHA_A}a")));
    assert!(!is_valid_sha40("gggggggggggggggggggggggggggggggggggggggg"));
}

#[test]
fn neon_lane_matching() {
    assert!(is_neon_lane("neon"));
    assert!(is_neon_lane("NEON"));
    assert!(is_neon_lane("neon-fast"));
    assert!(is_neon_lane("neon-gate"));
    assert!(!is_neon_lane("neonx"));
    assert!(!is_neon_lane("review-a"));
}

#[test]
fn trusted_poster_pins_login_id_and_bot_flag() {
    let policy = policy_with_bots();
    assert!(is_trusted_poster(
        &policy,
        &bot_comment("review-bot-a", 1001, 10, "")
    ));
    // Wrong ID for matching login -> rejected.
    assert!(!is_trusted_poster(
        &policy,
        &bot_comment("review-bot-a", 9999, 10, "")
    ));
    // Wrong login for matching ID -> rejected.
    assert!(!is_trusted_poster(
        &policy,
        &bot_comment("impostor-bot", 1001, 10, "")
    ));
    // Human account (`is_bot == false`) -> rejected even if login+id match.
    let mut human = bot_comment("review-bot-a", 1001, 10, "");
    human.is_bot = false;
    assert!(!is_trusted_poster(&policy, &human));
    // Policy entry with `is_bot == false` is never trusted.
    let mut non_bot_policy = QueuePolicy::default();
    non_bot_policy.trusted_posters.push(TrustedPoster {
        login: "human-user".into(),
        id: 2001,
        is_bot: false,
    });
    assert!(!is_trusted_poster(
        &non_bot_policy,
        &bot_comment("human-user", 2001, 10, "")
    ));
}

#[test]
fn parse_receipt_requires_exact_head_and_top_eight_header_lines() {
    let valid = bot_comment(
        "review-bot-a",
        1001,
        100,
        &format!("\n\nLANE: review-a\nHEAD: {SHA_A}\nVERDICT: PASS\ndetails"),
    );
    let parsed = parse_receipt(&valid, SHA_A).expect("valid receipt");
    assert_eq!(parsed.lane, "review-a");
    assert_eq!(parsed.verdict, Verdict::Pass);

    // Prefix SHA is rejected (no prefix spoofing).
    let short_sha = bot_comment(
        "review-bot-a",
        1001,
        100,
        &receipt_body("review-a", &SHA_A[..7], "PASS"),
    );
    assert!(parse_receipt(&short_sha, SHA_A).is_none());

    // Wrong SHA is rejected.
    let stale = bot_comment(
        "review-bot-a",
        1001,
        100,
        &receipt_body("review-a", SHA_B, "PASS"),
    );
    assert!(parse_receipt(&stale, SHA_A).is_none());

    // Header buried past top 8 non-empty lines is rejected.
    let buried = bot_comment(
        "review-bot-a",
        1001,
        100,
        &format!("1\n2\n3\n4\n5\n6\n7\n8\nLANE: review-a\nHEAD: {SHA_A}\nVERDICT: PASS\n"),
    );
    assert!(parse_receipt(&buried, SHA_A).is_none());
}

#[test]
fn full_body_verdict_fail_veto_overrides_header_pass() {
    let body = format!(
        "LANE: review-a\nHEAD: {SHA_A}\nVERDICT: PASS\nline4\nline5\nline6\nline7\nline8\nline9\nVERDICT: FAIL\n"
    );
    let c = bot_comment("review-bot-a", 1001, 200, &body);
    let parsed = parse_receipt(&c, SHA_A).expect("parsed with veto");
    assert_eq!(parsed.verdict, Verdict::Fail);
}

#[test]
fn lane_x_fail_not_cleared_by_lane_y_pass() {
    let policy = policy_with_bots();
    let pr = base_pr(vec![
        bot_comment(
            "review-bot-a",
            1001,
            100,
            &receipt_body("lane-x", SHA_A, "FAIL"),
        ),
        bot_comment(
            "review-bot-b",
            1002,
            200,
            &receipt_body("lane-y", SHA_A, "PASS"),
        ),
    ]);
    let eval = evaluate_receipts(&policy, &pr);
    assert!(!eval.valid);
    assert_eq!(eval.uncleared_fails, vec!["lane-x"]);
    assert_eq!(eval.reason.as_deref(), Some("uncleared_fail"));
}

#[test]
fn lane_x_fail_cleared_by_later_lane_x_pass_at_same_head() {
    let policy = policy_with_bots();
    let pr = base_pr(vec![
        bot_comment(
            "review-bot-a",
            1001,
            100,
            &receipt_body("lane-x", SHA_A, "FAIL"),
        ),
        bot_comment(
            "review-bot-a",
            1001,
            200,
            &receipt_body("lane-x", SHA_A, "PASS"),
        ),
    ]);
    let eval = evaluate_receipts(&policy, &pr);
    assert!(eval.valid);
    assert!(eval.uncleared_fails.is_empty());
    assert_eq!(eval.non_author_passes, vec!["lane-x"]);
}

#[test]
fn same_timestamp_tie_breaks_fail_closed() {
    let policy = policy_with_bots();
    let pr = base_pr(vec![
        bot_comment(
            "review-bot-a",
            1001,
            150,
            &receipt_body("lane-x", SHA_A, "PASS"),
        ),
        bot_comment(
            "review-bot-a",
            1001,
            150,
            &receipt_body("lane-x", SHA_A, "FAIL"),
        ),
    ]);
    let eval = evaluate_receipts(&policy, &pr);
    assert!(!eval.valid);
    assert_eq!(eval.uncleared_fails, vec!["lane-x"]);
}

#[test]
fn new_head_sha_clears_old_fail_and_requires_fresh_pass() {
    let policy = policy_with_bots();
    let mut pr = base_pr(vec![
        bot_comment(
            "review-bot-a",
            1001,
            100,
            &receipt_body("lane-x", SHA_A, "FAIL"),
        ),
        bot_comment(
            "review-bot-b",
            1002,
            200,
            &receipt_body("lane-y", SHA_B, "PASS"),
        ),
    ]);
    pr.head_sha = SHA_B.into();
    let eval = evaluate_receipts(&policy, &pr);
    assert!(eval.valid);
    assert!(eval.uncleared_fails.is_empty());
}

#[test]
fn author_lane_excluded_from_non_author_pass() {
    let policy = policy_with_bots();
    let pr = base_pr(vec![bot_comment(
        "review-bot-a",
        1001,
        100,
        &receipt_body("author-lane", SHA_A, "PASS"),
    )]);
    let eval = evaluate_receipts(&policy, &pr);
    assert!(!eval.valid);
    assert!(eval.non_author_passes.is_empty());
    assert_eq!(eval.reason.as_deref(), Some("missing_non_author_pass"));
}

#[test]
fn untrusted_bot_id_ignored_during_evaluation() {
    let policy = policy_with_bots();
    let pr = base_pr(vec![bot_comment(
        "review-bot-a",
        9999,
        100,
        &receipt_body("review-a", SHA_A, "PASS"),
    )]);
    let eval = evaluate_receipts(&policy, &pr);
    assert!(!eval.valid);
    assert_eq!(eval.reason.as_deref(), Some("missing_non_author_pass"));
}

#[test]
fn gate_path_requires_distinct_neon_pass_and_another_non_author_pass() {
    let policy = policy_with_bots();
    // Missing Neon -> fail.
    let mut pr = base_pr(vec![
        bot_comment(
            "review-bot-a",
            1001,
            100,
            &receipt_body("review-a", SHA_A, "PASS"),
        ),
        bot_comment(
            "review-bot-b",
            1002,
            110,
            &receipt_body("review-b", SHA_A, "PASS"),
        ),
    ]);
    pr.gate_path = true;
    let eval_no_neon = evaluate_receipts(&policy, &pr);
    assert!(!eval_no_neon.valid);
    assert_eq!(eval_no_neon.reason.as_deref(), Some("missing_neon_pass"));

    // Only Neon (not distinct pair of non-author + Neon) -> fail.
    pr.comments = vec![bot_comment(
        "neon-bot",
        1003,
        120,
        &receipt_body("neon", SHA_A, "PASS"),
    )];
    let eval_only_neon = evaluate_receipts(&policy, &pr);
    assert!(!eval_only_neon.valid);
    assert_eq!(
        eval_only_neon.reason.as_deref(),
        Some("missing_distinct_non_author_pass")
    );

    // Non-author lane + distinct Neon lane (`neon-fast`) -> pass!
    pr.comments.push(bot_comment(
        "review-bot-a",
        1001,
        130,
        &receipt_body("review-a", SHA_A, "PASS"),
    ));
    pr.comments[0] = bot_comment(
        "neon-bot",
        1003,
        120,
        &receipt_body("neon-fast", SHA_A, "PASS"),
    );
    let eval_ok = evaluate_receipts(&policy, &pr);
    assert!(eval_ok.valid);
    assert_eq!(eval_ok.neon_passes, vec!["neon-fast"]);
}

#[test]
fn gate_path_without_neon_requirement_allows_single_non_author_pass() {
    let mut policy = policy_with_bots();
    policy.require_neon_on_gate_path = false;
    let mut pr = base_pr(vec![bot_comment(
        "review-bot-a",
        1001,
        100,
        &receipt_body("review-a", SHA_A, "PASS"),
    )]);
    pr.gate_path = true;
    assert!(evaluate_receipts(&policy, &pr).valid);
}

#[test]
fn invalid_pr_head_sha_fails_closed() {
    let policy = policy_with_bots();
    let mut pr = base_pr(vec![]);
    pr.head_sha = "not-a-sha".into();
    let eval = evaluate_receipts(&policy, &pr);
    assert!(!eval.valid);
    assert_eq!(eval.reason.as_deref(), Some("invalid_head_sha"));
}

#[test]
fn receipt_edge_cases_veto_without_lane_and_out_of_order_timestamps() {
    let policy = policy_with_bots();
    // Invalid expected_head_sha returns None.
    let c = bot_comment(
        "review-bot-a",
        1001,
        100,
        &receipt_body("review-a", SHA_A, "PASS"),
    );
    assert!(parse_receipt(&c, "short").is_none());

    // Unknown verdict token or missing lane on PASS returns None.
    let unknown = bot_comment(
        "review-bot-a",
        1001,
        100,
        &receipt_body("review-a", SHA_A, "MAYBE"),
    );
    assert!(parse_receipt(&unknown, SHA_A).is_none());
    let no_lane_pass = bot_comment(
        "review-bot-a",
        1001,
        100,
        &format!("HEAD: {SHA_A}\nVERDICT: PASS\n"),
    );
    assert!(parse_receipt(&no_lane_pass, SHA_A).is_none());

    // Veto FAIL with matching HEAD but missing LANE still produces an unattributed fail.
    let no_lane_fail = bot_comment(
        "review-bot-a",
        1001,
        100,
        &format!("HEAD: {SHA_A}\nVERDICT: FAIL\n"),
    );
    let parsed_fail = parse_receipt(&no_lane_fail, SHA_A).expect("unattributed fail");
    assert_eq!(parsed_fail.lane, "_unattributed");
    assert_eq!(parsed_fail.verdict, Verdict::Fail);

    // Out-of-order comments: newer PASS first, older FAIL second -> newer PASS still wins;
    // same-timestamp FAIL followed by PASS -> FAIL still wins!
    let pr = base_pr(vec![
        bot_comment(
            "review-bot-a",
            1001,
            200,
            &receipt_body("lane-x", SHA_A, "PASS"),
        ),
        bot_comment(
            "review-bot-a",
            1001,
            100,
            &receipt_body("lane-x", SHA_A, "FAIL"),
        ),
        bot_comment(
            "review-bot-b",
            1002,
            150,
            &receipt_body("lane-y", SHA_A, "FAIL"),
        ),
        bot_comment(
            "review-bot-b",
            1002,
            150,
            &receipt_body("lane-y", SHA_A, "PASS"),
        ),
        bot_comment("review-bot-a", 1001, 120, "unparseable chatter"),
    ]);
    let eval = evaluate_receipts(&policy, &pr);
    assert!(!eval.valid);
    assert_eq!(eval.uncleared_fails, vec!["lane-y"]);
    assert_eq!(eval.non_author_passes, vec!["lane-x"]);
}

#[test]
fn punctuated_fail_tokens_recognized_in_header_and_body_veto() {
    let policy = policy_with_bots();
    for raw in ["FAIL:", "FAIL.", "FAIL!", "**FAIL**", "`FAIL`"] {
        let header_fail = bot_comment(
            "review-bot-a",
            1001,
            100,
            &receipt_body("lane-x", SHA_A, raw),
        );
        let parsed = parse_receipt(&header_fail, SHA_A).expect("punctuated header FAIL");
        assert_eq!(parsed.verdict, Verdict::Fail, "raw={raw}");

        let body_veto = bot_comment(
            "review-bot-a",
            1001,
            200,
            &format!("LANE: lane-x\nHEAD: {SHA_A}\nVERDICT: PASS\ndetails\nVERDICT: {raw}\n"),
        );
        let eval = evaluate_receipts(&policy, &base_pr(vec![body_veto]));
        assert!(!eval.valid, "veto failed for raw={raw}");
        assert_eq!(eval.uncleared_fails, vec!["lane-x"]);
    }
}
