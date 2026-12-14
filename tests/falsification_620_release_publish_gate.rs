//! #620 / review round 6: the path from the archive digest to the published
//! release, checked over EVERY workflow in `.github/workflows/`.
//!
//! Closed world: the jobs that touch a GitHub release (a `gh release` call, or
//! a `gh api` call on a releases path, in a `run:`; or a `uses:` naming a release
//! action) are exactly the pinned `TOUCHING` set. A new release-touching job fails
//! until it is added there, and it then has to satisfy every rule below.
//!
//! Rules over that set:
//! 1. `continue-on-error:` appears nowhere in a release-touching job, at job or
//!    step level.
//! 2. Only `publish-release` may gate on `always()`, `!cancelled()` or
//!    `failure()`. Every other release-touching job's `if:` must not contain one.
//! 3. A `release:` event trigger is carried by `RELEASE_TRIGGERED` workflows only.
//! 4. `publish-release` (release.yml) has the pinned `if:` and the pinned `needs:`
//!    set: every asset job and `verify`, `create-release` included.
//! 5. Producer jobs keep the `needs:` that their inputs come from (`NEEDS_SUPERSET`).
//! 6. The jobs that un-draft the release (`--draft=false`) are exactly `UNDRAFTING`.
//! 7. In a release-touching job, no `gh release upload` follows a `--draft=false`.
//! 8. No release-touching job needs a job that un-drafts the release.
//!
//! Each rule has a falsifier below that applies one mutation in memory and
//! asserts the checker refuses it.

use serde_yaml_ng::Value;
use std::collections::BTreeSet;
use std::path::Path;

const RELEASE_YML: &str = "release.yml";
const BINARY_YML: &str = "binary-release.yml";
const AUDIT_YML: &str = "release-audit.yml";
const PUBLISH: &str = "publish-release";

/// Every job that touches a release, as (workflow file, job id).
const TOUCHING: &[(&str, &str)] = &[
    (BINARY_YML, "ensure-release"),
    (BINARY_YML, "build"),
    (BINARY_YML, "checksums"),
    (AUDIT_YML, "tag-parity"),
    (RELEASE_YML, "create-release"),
    (RELEASE_YML, "checksums"),
    (RELEASE_YML, "dist-artifacts"),
    (RELEASE_YML, PUBLISH),
];

/// Workflows that may run on a `release:` event (rule 3).
const RELEASE_TRIGGERED: &[&str] = &[AUDIT_YML];

/// The jobs that un-draft the release (rule 6).
const UNDRAFTING: &[(&str, &str)] = &[(RELEASE_YML, PUBLISH), (BINARY_YML, "checksums")];

/// `needs:` each producer keeps, as a superset (rule 5).
const NEEDS_SUPERSET: &[(&str, &str, &[&str])] = &[
    (RELEASE_YML, "create-release", &["verify"]),
    (
        RELEASE_YML,
        "checksums",
        &["verify", "create-release", "build-binaries"],
    ),
    (RELEASE_YML, "dist-artifacts", &["verify", "checksums"]),
    (BINARY_YML, "build", &["ensure-release"]),
    (BINARY_YML, "checksums", &["ensure-release", "build"]),
];

/// `needs:` of `publish-release`, exactly (rule 4).
const PUBLISH_NEEDS: &[&str] = &[
    "verify",
    "create-release",
    "build-binaries",
    "checksums",
    "dist-artifacts",
];

/// `if:` of `publish-release`, exactly (rule 4): the folded `>-` value.
const PUBLISH_IF: &str = "always() && needs.verify.result == 'success' && needs.create-release.result == 'success' && !contains(needs.*.result, 'failure') && !contains(needs.*.result, 'cancelled')";

type Wfs = [(String, Value)];

fn workflows() -> Vec<(String, Value)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows");
    let mut out: Vec<(String, Value)> = std::fs::read_dir(&dir)
        .expect("read .github/workflows")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "yml"))
        .map(|p| {
            let name = p
                .file_name()
                .expect("file name")
                .to_string_lossy()
                .into_owned();
            let text = std::fs::read_to_string(&p).expect("read workflow");
            let wf: Value =
                serde_yaml_ng::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, wf)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn all_jobs(wfs: &Wfs) -> Vec<(String, String, Value)> {
    let mut out = Vec::new();
    for (file, wf) in wfs {
        if let Some(jobs) = wf["jobs"].as_mapping() {
            for (k, j) in jobs {
                if let Some(id) = k.as_str() {
                    out.push((file.clone(), id.to_owned(), j.clone()));
                }
            }
        }
    }
    out
}

fn job(wfs: &Wfs, file: &str, id: &str) -> Result<Value, String> {
    wfs.iter()
        .find(|(n, _)| n == file)
        .and_then(|(_, wf)| wf["jobs"].get(id).cloned())
        .ok_or_else(|| format!("{file}: no job '{id}'"))
}

fn steps(j: &Value) -> Vec<Value> {
    j["steps"].as_sequence().cloned().unwrap_or_default()
}

fn run_of(s: &Value) -> &str {
    s["run"].as_str().unwrap_or("")
}

fn touches_release(j: &Value) -> bool {
    steps(j).iter().any(|s| {
        let uses = s["uses"].as_str().unwrap_or("").to_ascii_lowercase();
        // `gh release <verb>`, or a `gh api` call on a releases path. A plain
        // URL such as a `/releases/download/` link is a download, not a call.
        let run = run_of(s);
        run.contains("gh release")
            || (run.contains("gh api") && run.contains("/releases"))
            || uses.contains("release")
    })
}

fn needs_of(j: &Value) -> BTreeSet<String> {
    match &j["needs"] {
        Value::String(s) => std::iter::once(s.clone()).collect(),
        Value::Sequence(seq) => seq
            .iter()
            .filter_map(|x| x.as_str().map(str::to_owned))
            .collect(),
        _ => BTreeSet::new(),
    }
}

fn has_key(v: &Value, key: &str) -> bool {
    match v {
        Value::Mapping(m) => m
            .iter()
            .any(|(k, x)| k.as_str() == Some(key) || has_key(x, key)),
        Value::Sequence(s) => s.iter().any(|x| has_key(x, key)),
        _ => false,
    }
}

fn has_release_trigger(wf: &Value) -> bool {
    let Some(m) = wf.as_mapping() else {
        return false;
    };
    m.iter().any(|(k, v)| {
        let is_on = k.as_str() == Some("on") || *k == Value::Bool(true);
        let names_release = match v {
            Value::Mapping(t) => t.get("release").is_some(),
            Value::Sequence(s) => s.iter().any(|x| x.as_str() == Some("release")),
            Value::String(s) => s == "release",
            _ => false,
        };
        is_on && names_release
    })
}

/// Rule 7: the last `gh release upload` must come before the first `--draft=false`,
/// by (step index, byte offset in the run text).
fn undraft_after_uploads(j: &Value) -> Result<(), String> {
    let mut last_upload: Option<(usize, usize)> = None;
    let mut first_undraft: Option<(usize, usize)> = None;
    for (i, s) in steps(j).iter().enumerate() {
        let run = run_of(s);
        if let Some(p) = run.rfind("gh release upload") {
            last_upload = last_upload.max(Some((i, p)));
        }
        if let Some(p) = run.find("--draft=false") {
            let at = (i, p);
            first_undraft = Some(first_undraft.map_or(at, |f| f.min(at)));
        }
    }
    match (last_upload, first_undraft) {
        (Some(u), Some(d)) if d <= u => Err(format!(
            "un-draft at {d:?} runs before the last asset upload at {u:?}"
        )),
        _ => Ok(()),
    }
}

fn pairs(set: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    set.iter()
        .map(|(f, i)| (f.to_string(), i.to_string()))
        .collect()
}

/// Closed world: the release-touching jobs are exactly `TOUCHING`.
fn rule_closed_world(touching: &[(String, String, Value)]) -> Result<(), String> {
    let got: BTreeSet<(String, String)> = touching
        .iter()
        .map(|(f, i, _)| (f.clone(), i.clone()))
        .collect();
    let want = pairs(TOUCHING);
    if got == want {
        return Ok(());
    }
    let extra: Vec<_> = got.difference(&want).collect();
    let gone: Vec<_> = want.difference(&got).collect();
    Err(format!(
        "release-touching jobs differ from the pinned set: unexpected {extra:?}, missing {gone:?}"
    ))
}

/// Rule 3: only `RELEASE_TRIGGERED` workflows run on a `release:` event.
fn rule_release_triggers(wfs: &Wfs) -> Result<(), String> {
    let got: BTreeSet<&str> = wfs
        .iter()
        .filter(|(_, w)| has_release_trigger(w))
        .map(|(n, _)| n.as_str())
        .collect();
    let want: BTreeSet<&str> = RELEASE_TRIGGERED.iter().copied().collect();
    if got == want {
        Ok(())
    } else {
        Err(format!(
            "workflows with a release trigger: {got:?}, pinned {want:?}"
        ))
    }
}

/// Rules 1, 2, 7 and 8, each per release-touching job.
fn rule_per_job(file: &str, id: &str, j: &Value) -> Result<(), String> {
    let label = format!("{file}: job '{id}'");
    if has_key(j, "continue-on-error") {
        return Err(format!(
            "{label}: continue-on-error is not allowed on a release job"
        ));
    }
    if !(file == RELEASE_YML && id == PUBLISH) {
        if let Some(cond) = j["if"].as_str() {
            for bad in ["always()", "!cancelled()", "failure()"] {
                if cond.contains(bad) {
                    return Err(format!("{label}: if: contains {bad}, only {PUBLISH} may"));
                }
            }
        }
    }
    undraft_after_uploads(j).map_err(|e| format!("{label}: {e}"))?;
    for n in needs_of(j) {
        if UNDRAFTING.contains(&(file, n.as_str())) {
            return Err(format!("{label}: needs '{n}', which un-drafts the release"));
        }
    }
    Ok(())
}

/// Rule 4: `publish-release` has the pinned `if:` and `needs:`.
fn rule_publish(wfs: &Wfs) -> Result<(), String> {
    let publish = job(wfs, RELEASE_YML, PUBLISH)?;
    if publish["if"].as_str() != Some(PUBLISH_IF) {
        return Err(format!("{PUBLISH}: if: differs from the pinned gate"));
    }
    let want: BTreeSet<String> = PUBLISH_NEEDS.iter().map(|s| s.to_string()).collect();
    let have = needs_of(&publish);
    if have == want {
        Ok(())
    } else {
        Err(format!("{PUBLISH}: needs {have:?}, pinned {want:?}"))
    }
}

/// Rule 5: each producer keeps the `needs:` its inputs come from.
fn rule_needs_superset(wfs: &Wfs) -> Result<(), String> {
    for (file, id, req) in NEEDS_SUPERSET {
        let have = needs_of(&job(wfs, file, id)?);
        let missing: Vec<_> = req.iter().filter(|r| !have.contains(**r)).collect();
        if !missing.is_empty() {
            return Err(format!("{file}: job '{id}' lost needs {missing:?}"));
        }
    }
    Ok(())
}

/// Rule 6: the un-draft jobs are exactly `UNDRAFTING`.
fn rule_undraft_set(touching: &[(String, String, Value)]) -> Result<(), String> {
    let got: BTreeSet<(String, String)> = touching
        .iter()
        .filter(|(_, _, j)| steps(j).iter().any(|s| run_of(s).contains("--draft=false")))
        .map(|(f, i, _)| (f.clone(), i.clone()))
        .collect();
    let want = pairs(UNDRAFTING);
    if got == want {
        Ok(())
    } else {
        Err(format!("un-draft jobs {got:?}, pinned {want:?}"))
    }
}

/// Returns Err naming the first rule that the workflows break.
fn check_release_path(wfs: &Wfs) -> Result<(), String> {
    let touching: Vec<(String, String, Value)> = all_jobs(wfs)
        .into_iter()
        .filter(|(_, _, j)| touches_release(j))
        .collect();
    rule_closed_world(&touching)?;
    rule_release_triggers(wfs)?;
    for (file, id, j) in &touching {
        rule_per_job(file, id, j)?;
    }
    rule_publish(wfs)?;
    rule_needs_superset(wfs)?;
    rule_undraft_set(&touching)
}

// ── Mutations: each changes the parsed workflows in memory ──────────────

fn job_mut<'a>(wfs: &'a mut Wfs, file: &str, id: &str) -> &'a mut Value {
    let (_, wf) = wfs.iter_mut().find(|(n, _)| n == file).expect("workflow");
    &mut wf["jobs"][id]
}

fn step_mut<'a>(j: &'a mut Value, name: &str) -> &'a mut Value {
    j["steps"]
        .as_sequence_mut()
        .expect("steps")
        .iter_mut()
        .find(|s| s["name"].as_str() == Some(name))
        .expect("step")
}

fn refused(mutate: impl FnOnce(&mut Vec<(String, Value)>), what: &str) -> String {
    let mut wfs = workflows();
    check_release_path(&wfs).expect("the committed workflows pass");
    mutate(&mut wfs);
    check_release_path(&wfs).expect_err(what)
}

fn run_step(text: &str) -> Value {
    serde_yaml_ng::from_str(text).expect("step")
}

#[test]
fn release_path_passes_on_the_committed_workflows() {
    if let Err(e) = check_release_path(&workflows()) {
        panic!("#620: release path broken: {e}");
    }
}

#[test]
fn f_closed_world_refuses_a_new_release_uploading_job() {
    let err = refused(
        |wfs| {
            let copy = job(wfs, RELEASE_YML, "dist-artifacts").expect("job");
            *job_mut(wfs, RELEASE_YML, "leak") = copy;
        },
        "a new job that touches the release",
    );
    assert!(err.contains("unexpected"), "unexpected failure: {err}");
}

#[test]
fn f_rule3_refuses_a_release_trigger_on_another_workflow() {
    let err = refused(
        |wfs| {
            let (_, wf) = wfs.iter_mut().find(|(n, _)| n == BINARY_YML).expect("wf");
            wf["on"]["release"] = Value::Null;
        },
        "release trigger on binary-release.yml",
    );
    assert!(err.contains("release trigger"), "unexpected failure: {err}");
}

#[test]
fn f_rule1_refuses_continue_on_error_on_the_upload_step() {
    refused(
        |wfs| {
            let j = job_mut(wfs, RELEASE_YML, "checksums");
            step_mut(j, "Upload to GitHub Release")["continue-on-error"] = Value::Bool(true);
        },
        "continue-on-error on the upload step",
    );
}

#[test]
fn f_rule1_refuses_continue_on_error_on_the_publish_job() {
    refused(
        |wfs| {
            job_mut(wfs, RELEASE_YML, PUBLISH)["continue-on-error"] = Value::Bool(true);
        },
        "continue-on-error on publish-release",
    );
}

#[test]
fn f_rule2_refuses_always_on_dist_artifacts() {
    let err = refused(
        |wfs| {
            job_mut(wfs, RELEASE_YML, "dist-artifacts")["if"] =
                Value::String("always() && needs.verify.outputs.has_binaries == 'true'".into());
        },
        "always() on dist-artifacts",
    );
    assert!(err.contains("always()"), "unexpected failure: {err}");
}

#[test]
fn f_rule4_refuses_publish_if_without_the_failure_gate() {
    refused(
        |wfs| {
            job_mut(wfs, RELEASE_YML, PUBLISH)["if"] =
                Value::String(PUBLISH_IF.replace("!contains(needs.*.result, 'failure') && ", ""));
        },
        "publish-release if: without the failure gate",
    );
}

#[test]
fn f_rule4_refuses_publish_needs_without_checksums() {
    let err = refused(
        |wfs| {
            let keep: Vec<Value> = PUBLISH_NEEDS
                .iter()
                .filter(|n| **n != "checksums")
                .map(|n| Value::String(n.to_string()))
                .collect();
            job_mut(wfs, RELEASE_YML, PUBLISH)["needs"] = Value::Sequence(keep);
        },
        "publish-release needs without checksums",
    );
    assert!(err.contains("needs"), "unexpected failure: {err}");
}

#[test]
fn f_rule5_refuses_dist_artifacts_without_checksums() {
    let err = refused(
        |wfs| {
            job_mut(wfs, RELEASE_YML, "dist-artifacts")["needs"] =
                Value::Sequence(vec![Value::String("verify".into())]);
        },
        "dist-artifacts needs without checksums",
    );
    assert!(err.contains("lost needs"), "unexpected failure: {err}");
}

#[test]
fn f_rule6_refuses_a_new_undraft_step_on_dist_artifacts() {
    let err = refused(
        |wfs| {
            job_mut(wfs, RELEASE_YML, "dist-artifacts")["steps"]
                .as_sequence_mut()
                .expect("steps")
                .push(run_step("run: gh release edit v --draft=false"));
        },
        "dist-artifacts un-drafts the release",
    );
    assert!(err.contains("un-draft"), "unexpected failure: {err}");
}

#[test]
fn f_rule7_refuses_undraft_before_the_asset_upload() {
    let err = refused(
        |wfs| {
            job_mut(wfs, BINARY_YML, "checksums")["steps"]
                .as_sequence_mut()
                .expect("steps")
                .insert(0, run_step("run: gh release edit v --draft=false"));
        },
        "un-draft step above the upload",
    );
    assert!(err.contains("runs before"), "unexpected failure: {err}");
}

#[test]
fn f_rule8_refuses_a_job_that_needs_the_undrafting_job() {
    let err = refused(
        |wfs| {
            job_mut(wfs, RELEASE_YML, "dist-artifacts")["needs"] = Value::Sequence(vec![
                Value::String("verify".into()),
                Value::String("checksums".into()),
                Value::String(PUBLISH.into()),
            ]);
        },
        "a release job needs publish-release",
    );
    assert!(err.contains("un-drafts"), "unexpected failure: {err}");
}
