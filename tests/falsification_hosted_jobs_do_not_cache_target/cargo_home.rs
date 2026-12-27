//! No self-hosted job may cache the cargo home that all jobs of a machine share:
//! saving or restoring it rewrites crate sources under another build (#1082).
//!
//! The rule of `scripts/lint-rust-cache-guard.sh`, on parsed YAML: anchors, flow
//! style, quotes and comments are the parser's business and not ours.

use super::scan::{cached_paths, runs_on, workflow_files};
use serde_yaml_ng::Value;

/// `runs-on` names nothing but images that GitHub hosts. Anything else is ours,
/// also a name that is put together at run time.
fn is_hosted(job: &Value) -> bool {
    let image = |label: &str| {
        let l = label.trim();
        let known = ["ubuntu-", "macos-", "windows-"];
        !l.contains("${{") && known.iter().any(|p| l.starts_with(p))
    };
    runs_on(job).is_some_and(|on| on.split(',').all(image))
}

/// The cargo home that reaches a step belongs to this job alone: it starts with
/// the folder GitHub gives the job. It may lie beside that folder, as in five
/// workflows here, if the job's name is in it; it climbs no further.
fn is_private(doc: &Value, job: &Value, step: &Value) -> bool {
    let home = [step, job, doc]
        .into_iter()
        .find_map(|at| at["env"].get("CARGO_HOME"));
    let own = |h: &str| {
        let h = h.replace(' ', "").to_ascii_lowercase();
        let given = ["${{github.workspace}}", "${{runner.temp}}"];
        let inside = given.iter().find_map(|g| h.strip_prefix(g));
        inside.is_some_and(|rest| match rest.strip_prefix("/../") {
            Some(beside) => beside.contains("${{github.job}}") && !beside.contains(".."),
            None => !rest.contains(".."),
        })
    };
    home.and_then(Value::as_str).is_some_and(own)
}

/// Does a cached path lead to `.cargo`? It may be a glob, as `~/.cargo*` or
/// `~/*`, and Windows writes `\`.
fn names_dot_cargo(path: &str) -> bool {
    let at_home = path.starts_with('~');
    path.split(['/', '\\']).any(|part| {
        let hit = glob::Pattern::new(part).is_ok_and(|p| p.matches(".cargo"));
        hit && (at_home || part.starts_with('.'))
    })
}

/// What is wrong with one step of a self-hosted job, if anything.
fn fault(step: &Value, private: bool) -> Option<&'static str> {
    let uses = step["uses"].as_str()?.to_ascii_lowercase();
    let implicit = [
        "swatinem/rust-cache",
        "actions-rust-lang/setup-rust-toolchain",
    ];
    if implicit.iter().any(|a| uses.starts_with(a)) {
        return (!private).then_some("caches the shared cargo home");
    }
    if !uses.starts_with("actions/cache") {
        return None;
    }
    let paths = cached_paths(step);
    if paths.iter().any(|p| names_dot_cargo(p)) {
        return Some("names the shared ~/.cargo");
    }
    let by_name = |p: &String| p.to_ascii_uppercase().contains("CARGO_HOME");
    let by_name = paths.iter().any(by_name);
    (by_name && !private).then_some("names CARGO_HOME, which is the shared one here")
}

/// The workflow, with what `<<: *anchor` brings in.
fn parse(text: &str) -> Value {
    let mut doc: Value = serde_yaml_ng::from_str(text).unwrap();
    doc.apply_merge().unwrap();
    doc
}

/// `(self-hosted jobs with steps, faults)` of one workflow. A job that only
/// calls another workflow has no steps, so it proves nothing was read.
fn judge(name: &str, doc: &Value) -> (usize, Vec<String>) {
    let (mut seen, mut faults) = (0, Vec::new());
    for (id, job) in doc["jobs"].as_mapping().into_iter().flatten() {
        let steps = job["steps"].as_sequence().map_or(&[][..], Vec::as_slice);
        if is_hosted(job) || steps.is_empty() {
            continue;
        }
        seen += 1;
        for step in steps {
            if let Some(why) = fault(step, is_private(doc, job, step)) {
                faults.push(format!(
                    "{name}: {}: a step {why}",
                    id.as_str().unwrap_or("?")
                ));
            }
        }
    }
    (seen, faults)
}

#[test]
fn no_self_hosted_job_caches_the_shared_cargo_home() {
    let (mut seen, mut faults) = (0, Vec::new());
    for file in workflow_files() {
        let text = std::fs::read_to_string(&file).unwrap();
        let (n, f) = judge(&file.display().to_string(), &parse(&text));
        seen += n;
        faults.extend(f);
    }
    assert!(seen > 0, "no self-hosted job was read: the test is blind");
    assert!(faults.is_empty(), "{faults:#?}");
}

/// mutation: let `is_private` or `is_hosted` return true.
#[test]
fn the_cargo_home_rule_can_say_no() {
    let private = "env: {CARGO_HOME: '${{ github.workspace }}-home'}";
    let shared = "env: {CARGO_HOME: /home/x/.cargo}";
    let rust = "uses: Swatinem/rust-cache@v2";
    let cache = |path: &str| format!("uses: actions/cache@v6, with: {{path: '{path}'}}");
    let own = cache("${{ env.CARGO_HOME }}/registry");
    let beside = |to: &str| format!("env: {{CARGO_HOME: '${{{{ github.workspace }}}}{to}'}}");
    let run = |on: &str, job_env: &str, step: &str| {
        let env = if job_env.is_empty() {
            "x-none: 1"
        } else {
            job_env
        };
        let text = format!("jobs: {{j: {{runs-on: {on}, {env}, steps: [{{{step}}}]}}}}");
        judge("w", &parse(&text)).1.len()
    };
    let ours = "[self-hosted, clean-room]";
    for (on, env, step, want) in [
        (ours, "", rust, 1),
        (ours, shared, rust, 1),
        (ours, private, rust, 0),
        ("ubuntu-latest", "", rust, 0),
        ("'${{ matrix.os }}'", "", rust, 1),
        ("[ubuntu-latest, self-hosted]", "", rust, 1),
        (ours, "", "uses: SWATINEM/Rust-Cache@v2", 1),
        (
            ours,
            "",
            "uses: actions-rust-lang/setup-rust-toolchain@v1",
            1,
        ),
        (ours, private, &cache("~/.cargo/registry"), 1),
        (ours, "", &own, 1),
        (ours, private, &own, 0),
        (ours, "", &cache("state/x"), 0),
        (ours, "", &cache("state/*"), 0),
        // From the review of #2503: each of these was let through.
        (ours, "", &cache("${{ env.cargo_home }}/registry"), 1),
        (ours, "env: {CARGO_HOME: /tmp/runner.temp/cargo}", rust, 1),
        (
            ours,
            "env: {CARGO_HOME: '${{ runner.temp }}/../c'}",
            rust,
            1,
        ),
        (ours, private, &cache("~/.cargo*"), 1),
        (ours, &beside("/../h-${{ github.job }}"), rust, 0),
        (ours, &beside("/../../h-${{ github.job }}"), rust, 1),
        (ours, private, &cache("~/*"), 1),
        (ours, private, &cache(r"~\.cargo\registry"), 1),
        ("'ubuntu-${{ matrix.runner }}'", "", rust, 1),
    ] {
        assert_eq!(run(on, env, step), want, "{on} | {env} | {step}");
    }
    let step_env = format!("{rust}, {private}");
    assert_eq!(run(ours, "", &step_env), 0, "the step's own env reaches it");
    let anchored =
        "jobs: {a: {runs-on: ubuntu-latest, steps: &s [{uses: Swatinem/rust-cache@v2}]}, \
                    b: {runs-on: [self-hosted], steps: *s}}";
    let found = judge("w", &parse(anchored)).1.len();
    assert_eq!(found, 1, "a step behind an anchor counts");
    let merged = "x: &x {steps: [{uses: Swatinem/rust-cache@v2}]}\n\
                  jobs: {a: {runs-on: [self-hosted], <<: *x}}";
    let found = judge("w", &parse(merged)).1.len();
    assert_eq!(found, 1, "a step behind a merge key counts");
    let caller = "jobs: {a: {uses: ./.github/workflows/x.yml}}";
    assert_eq!(judge("w", &parse(caller)).0, 0, "a caller has no steps");
}
