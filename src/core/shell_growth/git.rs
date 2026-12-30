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
    check_repo(repo)?;
    let base = commit(repo, base)?;
    let head = commit(repo, head)?;
    let merge_base = merge_base(repo, &base, &head)?;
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

fn check_repo(repo: &Path) -> Result<(), ForjarError> {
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
    Ok(())
}

fn merge_base(repo: &Path, base: &str, head: &str) -> Result<String, ForjarError> {
    let found = run(repo, &["merge-base", base, head])?;
    if !found.status.success() {
        return Err(ForjarError::partial(format!(
            "no merge base of {base} and {head}"
        )));
    }
    Ok(text(&found.stdout))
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
        args.join(" "),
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

/// The name of a symlink in the listing. A git path never has two slashes in a
/// row, so no file can take this name.
fn link(path: &[u8]) -> Vec<u8> {
    [path, b"// (symlink)"].concat()
}

/// The bash files of one commit. A symlink with a shell name counts as a file of
/// its own kind, so a script cannot be swapped for a link to a file that is not
/// counted. Submodules and other symlinks do not count.
fn bash_files(repo: &Path, commit: &str, blobs: &mut Blobs) -> Result<Tree, ForjarError> {
    let listing = read(repo, &["ls-tree", "-r", "-z", "--full-tree", commit])?;
    let mut tree = Tree::new();
    for entry in listing.split(|b| *b == 0).filter(|e| !e.is_empty()) {
        record_entry(entry, blobs, &mut tree)?;
    }
    Ok(tree)
}

fn record_entry(entry: &[u8], blobs: &mut Blobs, tree: &mut Tree) -> Result<(), ForjarError> {
    let bad = || ForjarError::partial("git ls-tree printed a line that cannot be read");
    let tab = entry.iter().position(|b| *b == b'\t').ok_or_else(bad)?;
    let (meta, path) = (text(&entry[..tab]), &entry[tab + 1..]);
    let kind = candidate(path, meta.starts_with("100755"));
    if meta.starts_with("120000") && kind == Some(Kind::Named) {
        tree.insert(link(path), 0);
    }
    let Some(kind) = kind.filter(|_| meta.starts_with("100")) else {
        return Ok(());
    };
    let oid = meta.rsplit(' ').next().ok_or_else(bad)?;
    let blob = blobs.get(oid)?;
    if kind == Kind::Named || blob.shebang {
        tree.insert(path.to_vec(), blob.lines);
    }
    Ok(())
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
    read_renames(&read(repo, &args)?)
}

fn read_renames(out: &[u8]) -> Result<Renames, ForjarError> {
    let mut renames = Renames::new();
    let mut fields = out.split(|b| *b == 0);
    while let Some(status) = fields.next().filter(|s| !s.is_empty()) {
        let (old, new) = parse_rename(status, &mut fields)?;
        // git pairs only like with like: a link is renamed from a link
        renames.insert(link(new), link(old));
        renames.insert(new.to_vec(), old.to_vec());
    }
    Ok(renames)
}

fn parse_rename<'a>(
    status: &[u8],
    fields: &mut impl Iterator<Item = &'a [u8]>,
) -> Result<(&'a [u8], &'a [u8]), ForjarError> {
    let bad = || ForjarError::partial("git diff-tree printed a list that cannot be read");
    let (Some(old), Some(new)) = (fields.next(), fields.next()) else {
        return Err(bad());
    };
    let valid = status.starts_with(b"R") && !old.is_empty() && !new.is_empty();
    valid.then_some((old, new)).ok_or_else(bad)
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
