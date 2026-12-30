//! Reading both commits from git objects; never the working tree.
//!
//! Every error here means "not measured".

use super::{candidate, judge, Blobs, Kind, Renames, Report, Tree};
use crate::core::error::ForjarError;
use crate::core::gitenv::git_in;

use std::path::Path;
use std::process::Output;

/// The comparison and the commits it was made on.
#[derive(Debug)]
pub struct Measured {
    pub merge_base: String,
    pub head: String,
    pub report: Report,
}

/// Compare the merge base of `base` and `head` with `head`.
pub fn measure(repo: &Path, base: &str, head: &str) -> Result<Measured, ForjarError> {
    if !run(repo, &["rev-parse", "--git-dir"])?.status.success() {
        return Err(ForjarError::partial(format!(
            "{} is not a git repository",
            repo.display()
        )));
    }
    if text(&read(repo, &["rev-parse", "--is-shallow-repository"])?) != "false" {
        return Err(ForjarError::partial(
            "the clone is shallow, so its merge base can be wrong; fetch all commits",
        ));
    }
    let base = commit(repo, base)?;
    let head = commit(repo, head)?;
    let found = run(repo, &["merge-base", &base, &head])?;
    if !found.status.success() {
        return Err(ForjarError::partial(format!(
            "no merge base of {base} and {head}"
        )));
    }
    let merge_base = text(&found.stdout);
    let mut blobs = Blobs::open(repo)?;
    let before = bash_files(repo, &merge_base, &mut blobs)?;
    let after = bash_files(repo, &head, &mut blobs)?;
    blobs.close()?;
    let report = judge(before, after, &renames(repo, &merge_base, &head)?);
    Ok(Measured {
        merge_base,
        head,
        report,
    })
}

fn run(repo: &Path, args: &[&str]) -> Result<Output, ForjarError> {
    git_in(repo)
        .arg("--no-replace-objects")
        .args(args)
        .output()
        .map_err(|e| {
            ForjarError::partial(format!("git could not be run in {}: {e}", repo.display()))
        })
}

/// The output of a git command that has to succeed.
fn read(repo: &Path, args: &[&str]) -> Result<Vec<u8>, ForjarError> {
    let out = run(repo, args)?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    Err(ForjarError::partial(format!(
        "git {} failed: {}",
        args[0],
        text(&out.stderr)
    )))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim().to_string()
}

fn commit(repo: &Path, name: &str) -> Result<String, ForjarError> {
    let spec = format!("{name}^{{commit}}");
    let out = run(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &spec,
        ],
    )?;
    if !out.status.success() {
        return Err(ForjarError::partial(format!("unknown ref {name:?}")));
    }
    Ok(text(&out.stdout))
}

/// The bash files of one commit. Symlinks and submodules are not regular files.
fn bash_files(repo: &Path, commit: &str, blobs: &mut Blobs) -> Result<Tree, ForjarError> {
    let listing = read(repo, &["ls-tree", "-r", "-z", "--full-tree", commit])?;
    let mut tree = Tree::new();
    for entry in listing.split(|b| *b == 0).filter(|e| !e.is_empty()) {
        let bad = || ForjarError::partial("git ls-tree printed a line that cannot be read");
        let tab = entry.iter().position(|b| *b == b'\t').ok_or_else(bad)?;
        let (meta, path) = (text(&entry[..tab]), &entry[tab + 1..]);
        let regular = meta.starts_with("100");
        let Some(kind) = candidate(path).filter(|_| regular) else {
            continue;
        };
        let oid = meta.rsplit(' ').next().ok_or_else(bad)?;
        let blob = blobs.get(oid)?;
        if kind == Kind::Named || blob.shebang {
            tree.insert(path.to_vec(), blob.lines);
        }
    }
    Ok(tree)
}

/// The renames git finds, as `status, old, new` in NUL-ended fields.
fn renames(repo: &Path, from: &str, to: &str) -> Result<Renames, ForjarError> {
    let args = [
        "diff-tree",
        "-r",
        "-z",
        "-M",
        "-l0",
        "--name-status",
        "--diff-filter=R",
        from,
        to,
    ];
    let out = read(repo, &args)?;
    let fields: Vec<&[u8]> = out.split(|b| *b == 0).collect();
    Ok(fields
        .chunks_exact(3)
        .map(|c| (c[2].to_vec(), c[1].to_vec()))
        .collect())
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
