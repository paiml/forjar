//! The three light PR jobs (lockfile, examples-validate, file-health) read
//! nothing but the repository, so each carries `permissions: contents: read`
//! and checks out with `persist-credentials: false`.
//!
//! The test judges the parsed YAML and compares exact values. It does NOT
//! interpret shell: the two scripts that carry this PR's guarantees (the
//! examples-validate guard step, and gate's "Check required jobs" step) are
//! pinned verbatim below, byte for byte after YAML parsing, so any edit to
//! either script needs an edit to this file, which a reviewer sees.
//!
//! - job `permissions` are exactly `contents: read`; a workflow-level
//!   `permissions` is absent or no wider than read;
//! - no `continue-on-error` key on a light job, on any of its steps, on `gate`
//!   or on any `gate` step; a light job's `if` keeps its YAML value (absent
//!   stays absent; a bool or number fails); `gate`'s `if` is `always()`;
//! - every checkout step (`uses` matched case-insensitively) sets
//!   `persist-credentials` to the YAML bool false, and there is exactly one;
//! - `gate` needs both ci.yml jobs; its one step has exactly the keys
//!   name/env/run, with `env` pinned and `run` equal to `GATE_RUN`;
//! - the guard step has exactly the keys name/run and `run` equal to
//!   `GUARDS_RUN`, which contains the `--test` line for this target.
//!
//! mutation: each row of `mutants()` edits the workflow text in memory and the
//! checker must name the violation; the unmutated trees must be clean.

use serde_yaml_ng::Value;

const TARGET: &str = "falsification_ci_light_jobs_are_hardened";
const CODE_IF: &str = "needs.classify.outputs.code == 'true'";
/// examples-validate runs on pull requests too (#1836), so its `if` is the class alone.
const EXAMPLES_IF: &str = CODE_IF;
/// Its `if` until #1836: main only, so a guard a change broke went red after the merge.
const EXAMPLES_MAIN_ONLY_IF: &str =
    "github.event_name != 'pull_request' && (needs.classify.outputs.code == 'true')";
/// The `if` of a main-only job, pinned byte for byte (ORDER 222, #1592).
const ALIAS_IF: &str =
    "github.event_name != 'pull_request' && (needs.classify.outputs.roadmaps == 'true')";
/// dogfood-surface: always on main, on a pull request only for the named paths.
const SURFACE_IF: &str = "needs.classify.outputs.code == 'true' && needs.classify.outputs.gates != 'none' && (github.event_name != 'pull_request' || needs.classify.outputs.surface_pr == 'true')";
/// lint: every pull request that is code; main runs the same file by its push trigger.
const LINT_IF: &str =
    "needs.classify.outputs.code == 'true' && github.event_name == 'pull_request'";
const GUARD_NAME: &str =
    "Integration guards (examples, orphans, undo, quorum gates, nightly, version)";

fn read(rel: &str) -> String {
    let p = format!("{}/{rel}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {p}: {e}"))
}

fn parse(text: &str) -> Value {
    serde_yaml_ng::from_str(text).expect("workflow parses")
}

/// The examples-validate guard step's `run:`, pinned verbatim.
const GUARDS_RUN: &str = include_str!("fixtures/ci_examples_validate_guards_run.txt");

/// gate's "Check required jobs" `run:`, pinned verbatim.
const GATE_RUN: &str = include_str!("fixtures/ci_gate_required_jobs_run.txt");

fn steps(job: &Value) -> Vec<&Value> {
    job["steps"]
        .as_sequence()
        .map_or(vec![], |s| s.iter().collect())
}

fn keys(step: &Value) -> Vec<String> {
    step.as_mapping().map_or(vec![], |m| {
        m.keys()
            .filter_map(|k| k.as_str().map(String::from))
            .collect()
    })
}

fn wide_permissions(doc: &Value) -> bool {
    match doc.get("permissions") {
        None => false,
        Some(Value::String(s)) => s != "read-all",
        Some(Value::Mapping(m)) => m
            .values()
            .any(|v| !matches!(v.as_str(), Some("read" | "none"))),
        Some(_) => true,
    }
}

fn check_job(doc: &Value, name: &str, want_if: Option<&str>, out: &mut Vec<String>) {
    let job = &doc["jobs"][name];
    let mut want = serde_yaml_ng::Mapping::new();
    want.insert("contents".into(), "read".into());
    if job["permissions"] != Value::Mapping(want) {
        out.push(format!("{name}: permissions"));
    }
    if job.get("continue-on-error").is_some() {
        out.push(format!("{name}: continue-on-error (job)"));
    }
    if steps(job)
        .iter()
        .any(|s| s.get("continue-on-error").is_some())
    {
        out.push(format!("{name}: continue-on-error (step)"));
    }
    if job.get("if") != want_if.map(|s| Value::String(s.into())).as_ref() {
        out.push(format!("{name}: if"));
    }
    let checkouts: Vec<&Value> = steps(job)
        .into_iter()
        .filter(|s| {
            s["uses"]
                .as_str()
                .is_some_and(|u| u.to_ascii_lowercase().starts_with("actions/checkout@"))
        })
        .collect();
    if checkouts.len() != 1 {
        out.push(format!("{name}: checkout count {}", checkouts.len()));
    }
    if checkouts
        .iter()
        .any(|s| s["with"]["persist-credentials"] != Value::Bool(false))
    {
        out.push(format!("{name}: persist-credentials"));
    }
}

/// The alias step must be a bare `name` + `run`: an `if:` or `continue-on-error:`
/// on it would let a red alias test report a green job.
fn check_alias_step(job: &Value, out: &mut Vec<String>) {
    let st = steps(job);
    if st.len() != 2 || keys(st[1]) != ["name", "run"] {
        out.push("alias-map-guard: step shape".into());
    }
}

fn check_guard_step(ev: &Value, out: &mut Vec<String>) {
    let guards: Vec<&Value> = steps(ev)
        .into_iter()
        .filter(|s| s["name"].as_str() == Some(GUARD_NAME))
        .collect();
    if guards.len() != 1 {
        out.push(format!(
            "examples-validate: guard step count {}",
            guards.len()
        ));
        return;
    }
    if keys(guards[0]) != ["name", "run"] {
        out.push("examples-validate: guard step keys".into());
    }
    if guards[0]["run"].as_str() != Some(GUARDS_RUN) {
        out.push("examples-validate: guard run differs from the pinned script".into());
    }
}

fn check_gate(gate: &Value, out: &mut Vec<String>) {
    let mut got: Vec<&str> = gate["needs"]
        .as_sequence()
        .map_or(vec![], |s| s.iter().filter_map(Value::as_str).collect());
    got.sort_unstable();
    if got != ["ci", "classify", "dogfood-surface", "lint", "lockfile"] {
        out.push(format!(
            "gate: needs {got:?}, want exactly classify, ci, lint, lockfile, dogfood-surface"
        ));
    }
    if gate.get("if") != Some(&Value::String("always()".into())) {
        out.push("gate: if".into());
    }
    if gate.get("continue-on-error").is_some() {
        out.push("gate: continue-on-error".into());
    }
    let st = steps(gate);
    if st.len() != 1 {
        out.push(format!("gate: step count {}", st.len()));
        return;
    }
    if keys(st[0]) != ["name", "env", "run"] {
        out.push("gate: step keys".into());
    }
    let mut env = serde_yaml_ng::Mapping::new();
    env.insert("CODE".into(), "${{ needs.classify.outputs.code }}".into());
    env.insert("GATES".into(), "${{ needs.classify.outputs.gates }}".into());
    env.insert(
        "ROADMAPS".into(),
        "${{ needs.classify.outputs.roadmaps }}".into(),
    );
    env.insert("EVENT".into(), "${{ github.event_name }}".into());
    env.insert(
        "SURFACE_PR".into(),
        "${{ needs.classify.outputs.surface_pr }}".into(),
    );
    if st[0]["env"] != Value::Mapping(env) {
        out.push("gate: step env".into());
    }
    if st[0]["run"].as_str() != Some(GATE_RUN) {
        out.push("gate: run differs from the pinned script".into());
    }
}

/// The gate's needed jobs: `classify` and `lockfile` carry no `if`; `ci` carries
/// exactly CODE_IF (the build is the gate's own input, so its skip rule stays).
fn check_gate_needed_ifs(doc: &Value, out: &mut Vec<String>) {
    let pins: [(&str, Option<&str>); 5] = [
        ("classify", None),
        ("ci", Some(CODE_IF)),
        ("lint", Some(LINT_IF)),
        ("lockfile", None),
        ("dogfood-surface", Some(SURFACE_IF)),
    ];
    for (job, want) in pins {
        if doc["jobs"][job].get("if") != want.map(|s| Value::String(s.into())).as_ref() {
            out.push(format!("{job}: if (gate-needed job)"));
        }
    }
}

/// `gate` sees the Lint workflow only as one result: ci.yml must call that file, and a red
/// `clippy` or `file-health` must make the whole call red.
fn check_lint_call(ci: &Value, lint: &Value, out: &mut Vec<String>) {
    let called = ci["jobs"]["lint"]["uses"].as_str() == Some("./.github/workflows/lint.yml");
    if !called || lint["on"].get("workflow_call").is_none() {
        out.push("lint.yml: not called by ci.yml".into());
    }
    // Its own group: with `github.workflow` a call would share the group of its caller. A bare
    // `true` would cancel the run of main.
    let group = &lint["concurrency"];
    if group["group"].as_str() != Some("Lint-${{ github.head_ref || github.run_id }}")
        || group["cancel-in-progress"].as_str()
            != Some("${{ github.event_name == 'pull_request' }}")
    {
        out.push("lint.yml: concurrency".into());
    }
    for job in ["clippy", "file-health"] {
        if steps(&lint["jobs"][job])
            .iter()
            .any(|s| s.get("if").is_some())
        {
            out.push(format!("{job}: conditional step"));
        }
    }
    let clippy = &lint["jobs"]["clippy"];
    if clippy["steps"].as_sequence().is_none() || clippy.get("if").is_some() {
        out.push("clippy: missing or conditional".into());
    }
    if clippy.get("continue-on-error").is_some()
        || steps(clippy)
            .iter()
            .any(|s| s.get("continue-on-error").is_some())
    {
        out.push("clippy: continue-on-error".into());
    }
}

fn violations(ci: &str, lint: &str) -> Vec<String> {
    let (ci, lint) = (parse(ci), parse(lint));
    let mut out = Vec::new();
    check_job(&ci, "lockfile", None, &mut out);
    check_gate_needed_ifs(&ci, &mut out);
    check_job(&ci, "examples-validate", Some(EXAMPLES_IF), &mut out);
    check_job(&ci, "alias-map-guard", Some(ALIAS_IF), &mut out);
    check_alias_step(&ci["jobs"]["alias-map-guard"], &mut out);
    check_job(&lint, "file-health", None, &mut out);
    check_lint_call(&ci, &lint, &mut out);
    for (file, doc) in [("ci.yml", &ci), ("lint.yml", &lint)] {
        if wide_permissions(doc) {
            out.push(format!("{file}: workflow permissions"));
        }
    }
    check_guard_step(&ci["jobs"]["examples-validate"], &mut out);
    check_gate(&ci["jobs"]["gate"], &mut out);
    out
}

#[test]
fn the_light_jobs_are_hardened() {
    let v = violations(
        &read(".github/workflows/ci.yml"),
        &read(".github/workflows/lint.yml"),
    );
    assert!(v.is_empty(), "{v:#?}");
}

/// The pinned literal itself runs this target as a plain `--test` line of its
/// `cargo test` list, and reads both results with `exit 1` on failure.
#[test]
fn the_pinned_literals_say_what_this_pr_relies_on() {
    let lines: Vec<&str> = GUARDS_RUN.lines().collect();
    assert_eq!(lines[0], "cargo test --locked --no-fail-fast \\");
    assert!(
        lines.contains(&format!("--test {TARGET}").as_str()),
        "target line missing"
    );
    assert!(GATE_RUN.contains("if [ \"${{ needs.lockfile.result }}\" != \"success\" ]; then\n  echo \"lockfile preflight failed: ${{ needs.lockfile.result }}\"\n  exit 1\nfi\n"));
    assert!(GATE_RUN.contains("ok \"ci\" \"${{ needs.ci.result }}\" || exit 1\n"));
    assert!(!GATE_RUN.contains("examples-validate"));
    assert!(!GATE_RUN.contains("alias-map-guard"));
}

const SHA: &str = "3d3c42e5aac5ba805825da76410c181273ba90b1";

/// (name, file, old text, new text, replace every occurrence, expected violation)
type Mutant = (
    &'static str,
    &'static str,
    String,
    String,
    bool,
    &'static str,
);

#[rustfmt::skip]
fn mutants() -> Vec<Mutant> {
    let lock_name = "    name: lockfile-preflight\n";
    let verify = "      - name: Verify Cargo.lock is committed and current\n";
    let ex = format!("      - uses: Actions/checkout@{SHA}\n");
    let guards = format!("      - name: {GUARD_NAME}\n");
    let host = "          --test permission_deny_cli";
    let last = format!("{host} \\\n          --test {TARGET}");
    let first = "          cargo test --locked --no-fail-fast \\\n";
    let gate_step = "      - name: Check required jobs\n";
    let lock_if = "          if [ \"${{ needs.lockfile.result }}\" != \"success\" ]; then";
    let ci_ok = "          ok \"ci\" \"${{ needs.ci.result }}\" || exit 1";
    let ex_if = format!("    if: {EXAMPLES_IF}\n    needs: classify\n    name: examples-validate");
    let al_if = format!("    if: {ALIAS_IF}\n");
    let gate_needs = "needs: [classify, ci, lint, lockfile, dogfood-surface]";
    let ci_if = "  ci:\n    if: needs.classify.outputs.code == 'true'\n";
    let classify = "          if [ \"${{ needs.classify.result }}\" != \"success\" ]; then";
    let m = |n, f, o: &str, w: String, all, v| -> Mutant { (n, f, o.to_string(), w, all, v) };
    let (ci, li) = ("ci", "lint");
    let (g, s) = ("guard run differs", "gate: run differs");
    vec![
        m("lockfile if: false (bool)", ci, lock_name, format!("{lock_name}    if: false\n"), false, "lockfile: if",),
        m("file-health if: 0 (number)", li, "  file-health:\n    timeout-minutes: 15\n", "  file-health:\n    timeout-minutes: 15\n    if: 0\n".into(), false, "file-health: if",),
        m("examples-validate if loosened to bool", ci, &ex_if, "    if: true\n    needs: classify\n    name: examples-validate".into(), false, "examples-validate: if",),
        m("examples-validate main-only again (#1836)", ci, &ex_if, ex_if.replacen(EXAMPLES_IF, EXAMPLES_MAIN_ONLY_IF, 1), false, "examples-validate: if",),
        m("planted (b): examples-validate if: always()", ci, &ex_if, ex_if.replacen(&format!("    if: {EXAMPLES_IF}"), "    if: always()", 1), false, "examples-validate: if",),
        m("planted (a): gate-needed lockfile given an if", ci, lock_name, format!("{lock_name}    if: always()\n"), false, "lockfile: if",),
        m("gate-needed ci if loosened to true", ci, ci_if, "  ci:\n    if: true\n".into(), false, "ci: if (gate-needed job)",),
        m("mixed-case second checkout", ci, verify, format!("{ex}{verify}"), false, "checkout count 2",),
        m("file-health persist-credentials as string", li, "persist-credentials: false", "persist-credentials: \"false\"".into(), false, "file-health: persist-credentials",),
        m("lockfile persist-credentials true", ci, "        with:\n          persist-credentials: false\n      - name: Verify Cargo.lock", "        with:\n          persist-credentials: true\n      - name: Verify Cargo.lock" .into(), false, "lockfile: persist-credentials",),
        m("file-health permissions widened", li, "  file-health:\n    timeout-minutes: 15\n    permissions:\n      contents: read\n", "  file-health:\n    timeout-minutes: 15\n    permissions:\n      contents: write\n" .into(), false, "file-health: permissions",),
        m("workflow-level write-all", ci, "\nconcurrency:\n", "\npermissions: write-all\n\nconcurrency:\n".into(), false, "ci.yml: workflow permissions",),
        m("continue-on-error on a job", ci, lock_name, format!("{lock_name}    continue-on-error: true\n"), false, "lockfile: continue-on-error (job)",),
        m("continue-on-error on a step", ci, verify, format!("{verify}        continue-on-error: true\n"), false, "lockfile: continue-on-error (step)",),
        m("alias-map-guard job continue-on-error", ci, "  alias-map-guard:\n    timeout-minutes: 30\n", "  alias-map-guard:\n    timeout-minutes: 30\n    continue-on-error: true\n".into(), false, "alias-map-guard: continue-on-error (job)",),
        m("alias-map-guard step continue-on-error", ci, "      - name: Alias map guard\n", "      - name: Alias map guard\n        continue-on-error: true\n".into(), false, "alias-map-guard: continue-on-error (step)",),
        m("alias-map-guard step if: false", ci, "      - name: Alias map guard\n", "      - name: Alias map guard\n        if: false\n".into(), false, "alias-map-guard: step shape",),
        m("alias-map-guard if loosened", ci, &al_if, "    if: true\n".into(), false, "alias-map-guard: if",),
        m("gate drops lint from needs", ci, gate_needs, "needs: [classify, ci, lockfile, dogfood-surface]".into(), false, "gate: needs",),
        m("lint skipped by hand", ci, LINT_IF, "false".into(), false, "lint: if (gate-needed job)",),
        m("clippy continue-on-error", li, "  clippy:\n", "  clippy:\n    continue-on-error: true\n".into(), false, "clippy: continue-on-error",),
        m("lint.yml not callable", li, "  workflow_call:\n", String::new(), false, "lint.yml: not called by ci.yml",),
        m("Lint in the group of its caller", li, "group: Lint-", "group: ${{ github.workflow }}-".into(), false, "lint.yml: concurrency",),
        m("Lint cancels the run of main", li, "cancel-in-progress: ${{ github.event_name == 'pull_request' }}", "cancel-in-progress: true".into(), false, "lint.yml: concurrency",),
        m("clippy step switched off", li, "      - name: Clippy\n", "      - name: Clippy\n        if: false\n".into(), false, "clippy: conditional step",),
        m("file-health step switched off", li, "      - name: Max-lines ratchet on changed .rs files\n", "      - name: Max-lines ratchet on changed .rs files\n        if: false\n".into(), false, "file-health: conditional step",),
        m("gate drops lockfile from needs", ci, gate_needs, "needs: [classify, ci, lint, dogfood-surface]".into(), false, "gate: needs",),
        m("planted (c): gate needs spot-labels-guard added back", ci, gate_needs, "needs: [classify, ci, lint, lockfile, dogfood-surface, spot-labels-guard]".into(), false, "gate: needs",),
        m("gate drops dogfood-surface from needs", ci, gate_needs, "needs: [classify, ci, lint, lockfile]".into(), false, "gate: needs",),
        m("dogfood-surface main-only again", ci, SURFACE_IF, "github.event_name != 'pull_request'".into(), false, "dogfood-surface: if (gate-needed job)",),
        m("gate if: false", ci, "    if: always()\n", "    if: false\n".into(), false, "gate: if",),
        m("gate job continue-on-error", ci, "    if: always()\n", "    if: always()\n    continue-on-error: true\n".into(), false, "gate: continue-on-error",),
        m("gate step continue-on-error", ci, gate_step, format!("{gate_step}        continue-on-error: true\n"), false, "gate: step keys",),
        m("gate step if: false", ci, gate_step, format!("{gate_step}        if: false\n"), false, "gate: step keys",),
        m("gate step env changed", ci, "CODE: ${{ needs.classify.outputs.code }}", "CODE: 'true'".into(), false, "gate: step env",),
        m("guard step if: false", ci, &guards, format!("{guards}        if: false\n"), false, "guard step keys",),
        m("guard step continue-on-error", ci, &guards, format!("{guards}        continue-on-error: true\n"), false, "examples-validate: continue-on-error (step)",),
        m("target removed from the list", ci, &last, host.into(), false, g,),
        m("target in an inline # comment", ci, &last, format!("{host} # --test {TARGET}"), false, g,),
        m("target in a full-line comment", ci, &last, format!("{host}\n          # --test {TARGET}"), false, g,),
        m("target renamed (prefix match)", ci, &format!("--test {TARGET}"), format!("--test {TARGET}_noop"), false, g,),
        m("target passed to echo, not cargo", ci, &last, format!("{host}\n          echo --test {TARGET}"), false, g,),
        m("--no-fail-fast dropped", ci, first, "          cargo test --locked \\\n".into(), false, g,),
        m("cargo test --no-run", ci, first, "          cargo test --locked --no-fail-fast --no-run \\\n".into(), false, g,),
        m("target masked by || true", ci, &last, format!("{host} \\\n          --test {TARGET} || true"), false, g,),
        m("newline after ||", ci, &last, format!("{host} \\\n          --test {TARGET} ||\n          true"), false, g,),
        m("backslash-quote trick", ci, first, "          cargo test --locked --no-fail-fast \\\n          --test \"x\\\" \\\n".into(), false, g,),
        m("true || prefix", ci, first, "          true || cargo test --locked --no-fail-fast \\\n".into(), false, g,),
        m("if false wrap", ci, first, "          if false; then cargo test --locked --no-fail-fast \\\n".into(), false, g,),
        m("set +e in the guard step", ci, first, format!("          set +e\n{first}"), false, g,),
        m("lockfile result only in a comment", ci, lock_if, "          if true; then # [ \"${{ needs.lockfile.result }}\" != \"success\" ]".into(), false, s,),
        m("ci result only in a comment", ci, ci_ok, "          true # ok ci".into(), false, s,),
        m("ci exit 1 deleted", ci, ci_ok, "          ok \"ci\" \"${{ needs.ci.result }}\"".into(), false, s,),
        m("set +e in gate", ci, classify, format!("          set +e\n{classify}"), false, s,),
        m("gate echo All required jobs passed moved before checks", ci, classify, format!("          echo All required jobs passed\n{classify}"), false, s,),
    ]
}

#[test]
fn every_mutant_is_refused() {
    let (ci, lint) = (
        read(".github/workflows/ci.yml"),
        read(".github/workflows/lint.yml"),
    );
    let table = mutants();
    assert!(table.len() >= 30, "{} mutants", table.len());
    for (name, file, old, new, all, want) in table {
        let src = if file == "ci" { &ci } else { &lint };
        let n = src.matches(old.as_str()).count();
        assert!(
            n >= 1 && (all || n == 1),
            "{name}: old text occurs {n} times"
        );
        let mutated = src.replace(old.as_str(), &new);
        let (c, l) = if file == "ci" {
            (mutated.as_str(), lint.as_str())
        } else {
            (ci.as_str(), mutated.as_str())
        };
        let got = violations(c, l);
        assert!(
            got.iter().any(|g| g.contains(want)),
            "{name}: wanted `{want}`, got {got:?}"
        );
    }
}

/// With exact equality any change to a pinned script is red, so the only
/// controls are YAML-level: a YAML comment, and the words continue-on-error in
/// another step's `name:`.
#[test]
fn yaml_level_edits_next_to_real_checks_are_accepted() {
    let (ci, lint) = (
        read(".github/workflows/ci.yml"),
        read(".github/workflows/lint.yml"),
    );
    let edits: [(&str, String); 2] = [
        (
            "      - name: Integration guards (examples,",
            "      # a YAML comment: continue-on-error is not set here\n      - name: Integration guards (examples,".into(),
        ),
        (
            "      - name: Verify Cargo.lock is committed and current\n",
            "      - name: Verify Cargo.lock is committed and current (no continue-on-error)\n".into(),
        ),
    ];
    for (old, new) in edits {
        assert_eq!(ci.matches(old).count(), 1, "{old}");
        assert!(
            violations(&ci.replace(old, &new), &lint).is_empty(),
            "{old}"
        );
    }
}
