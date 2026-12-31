//! Reading both commits from git objects; never the working tree.
//!
//! Every error here means "not measured".

use super::{candidate, judge, Blobs, Kind, Renames, Report, Tree};
use crate::core::error::ForjarError;
use crate::core::gitenv::git_in;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Output;

const LINK_SUFFIX: &[u8] = b"// (symlink)";

type Links = BTreeMap<Vec<u8>, String>;

#[derive(Default)]
struct CommitState {
    tree: Tree,
    links: Links,
}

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
    let mut before = bash_files(repo, &merge_base, &mut blobs, None)?;
    let after = bash_files(repo, &head, &mut blobs, Some(&before.tree))?;
    blobs.close()?;
    let mut ren = renames(repo, &merge_base, &head)?;
    reject_retargeted_links(&mut before, &after, &mut ren);
    let report = judge(before.tree, after.tree, &ren);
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
    let found = run(repo, &["merge-base", "--all", base, head])?;
    if !found.status.success() {
        return Err(ForjarError::partial(format!(
            "no merge base of {base} and {head}"
        )));
    }
    let mut bases: Vec<String> = found
        .stdout
        .split(|b| *b == b'\n')
        .filter(|s| !s.is_empty())
        .map(text)
        .collect();
    match bases.len() {
        1 => Ok(bases.remove(0)),
        0 => Err(ForjarError::partial(format!(
            "no merge base of {base} and {head}"
        ))),
        _ => Err(ForjarError::partial(format!(
            "multiple merge bases of {base} and {head}; merge {base} first"
        ))),
    }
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
    [path, LINK_SUFFIX].concat()
}

/// The bash files of one commit. A symlink with a shell name (or replacing a
/// prior bash file) counts as a file of its own kind, so a script cannot be
/// swapped for a link to a file that is not counted. Submodules and other
/// symlinks do not count.
fn bash_files(
    repo: &Path,
    commit: &str,
    blobs: &mut Blobs,
    prior_bash: Option<&Tree>,
) -> Result<CommitState, ForjarError> {
    let listing = read(repo, &["ls-tree", "-r", "-z", "--full-tree", commit])?;
    if listing.is_empty() {
        return Ok(CommitState::default());
    }
    let body = listing
        .strip_suffix(b"\0")
        .ok_or_else(|| ForjarError::partial("git ls-tree printed a line that cannot be read"))?;
    let mut out = CommitState::default();
    for entry in body.split(|b| *b == 0) {
        record_entry(entry, blobs, prior_bash, &mut out)?;
    }
    Ok(out)
}

fn is_valid_mode(mode: &str) -> bool {
    mode.len() == 6 && mode.bytes().all(|b| matches!(b, b'0'..=b'7'))
}

fn is_hex_oid(oid: &str) -> bool {
    matches!(oid.len(), 40 | 64)
        && oid
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn parse_ls_meta(meta: &str) -> Option<(&str, &str, &str)> {
    let mut parts = meta.split(' ');
    let (Some(mode), Some(obj_type), Some(oid), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let ok =
        is_valid_mode(mode) && matches!(obj_type, "blob" | "commit" | "tree") && is_hex_oid(oid);
    ok.then_some((mode, obj_type, oid))
}

fn parse_ls_entry(entry: &[u8]) -> Result<(&str, &str, &str, &[u8]), ForjarError> {
    let bad = || ForjarError::partial("git ls-tree printed a line that cannot be read");
    let tab = entry.iter().position(|b| *b == b'\t').ok_or_else(bad)?;
    let (meta_bytes, path) = (&entry[..tab], &entry[tab + 1..]);
    if path.is_empty() {
        return Err(bad());
    }
    let meta = std::str::from_utf8(meta_bytes).map_err(|_| bad())?;
    let (mode, obj_type, oid) = parse_ls_meta(meta).ok_or_else(bad)?;
    Ok((mode, obj_type, oid, path))
}

fn is_exec_mode(mode: &str) -> bool {
    mode.starts_with("100")
        && mode
            .as_bytes()
            .get(3)
            .is_some_and(|b| matches!(b, b'1' | b'3' | b'5' | b'7'))
}

fn record_entry(
    entry: &[u8],
    blobs: &mut Blobs,
    prior_bash: Option<&Tree>,
    out: &mut CommitState,
) -> Result<(), ForjarError> {
    let (mode, obj_type, oid, path) = parse_ls_entry(entry)?;
    if mode == "120000" && obj_type == "blob" {
        record_symlink(path, oid, prior_bash, out);
    } else if mode.starts_with("100") && obj_type == "blob" {
        record_blob(path, is_exec_mode(mode), oid, blobs, &mut out.tree)?;
    }
    Ok(())
}

fn record_symlink(path: &[u8], oid: &str, prior_bash: Option<&Tree>, out: &mut CommitState) {
    let tracked = candidate(path, false) == Some(Kind::Named)
        || prior_bash.is_some_and(|prev| prev.contains_key(path));
    if tracked {
        out.tree.insert(link(path), 0);
        out.links.insert(path.to_vec(), oid.to_string());
    }
}

fn record_blob(
    path: &[u8],
    executable: bool,
    oid: &str,
    blobs: &mut Blobs,
    tree: &mut Tree,
) -> Result<(), ForjarError> {
    let Some(kind) = candidate(path, executable) else {
        return Ok(());
    };
    let blob = blobs.get(oid)?;
    if kind == Kind::Named || blob.shebang {
        tree.insert(path.to_vec(), blob.lines);
    }
    Ok(())
}

fn parent_dir(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|b| *b == b'/') {
        Some(i) => &path[..i],
        None => b"",
    }
}

fn reject_retargeted_links(before: &mut CommitState, after: &CommitState, renames: &mut Renames) {
    for (path, after_oid) in &after.links {
        let key = link(path);
        if before.links.get(path).is_some_and(|oid| oid != after_oid) {
            before.tree.remove(&key);
        }
        if before.tree.contains_key(path)
            || renamed_link_retargeted(path, &key, after_oid, &before.links, renames)
        {
            renames.remove(&key);
        }
    }
}

fn renamed_link_retargeted(
    new_path: &[u8],
    key: &[u8],
    after_oid: &str,
    before_links: &Links,
    renames: &Renames,
) -> bool {
    let Some(old_path) = renames
        .get(key)
        .and_then(|old_key| old_key.strip_suffix(LINK_SUFFIX))
    else {
        return false;
    };
    parent_dir(old_path) != parent_dir(new_path)
        || before_links.get(old_path).map(String::as_str) != Some(after_oid)
}

/// The renames git finds, as `status, old, new` in NUL-ended fields.
fn renames(repo: &Path, from: &str, to: &str) -> Result<Renames, ForjarError> {
    let args = [
        "diff-tree",
        "-r",
        "-z",
        "-M",
        "-l0",
        "--no-relative",
        "--name-status",
        "--diff-filter=R",
        from,
        to,
    ];
    read_renames(&read(repo, &args)?)
}

fn read_renames(out: &[u8]) -> Result<Renames, ForjarError> {
    if out.is_empty() {
        return Ok(Renames::new());
    }
    let bad = || ForjarError::partial("git diff-tree printed a list that cannot be read");
    let body = out.strip_suffix(b"\0").ok_or_else(bad)?;
    let mut renames = Renames::new();
    let mut fields = body.split(|b| *b == 0);
    while let Some(status) = fields.next() {
        let (old, new) = parse_rename(status, &mut fields)?;
        // git pairs only like with like: a link is renamed from a link
        renames.insert(link(new), link(old));
        renames.insert(new.to_vec(), old.to_vec());
    }
    Ok(renames)
}

fn is_rename_status(status: &[u8]) -> bool {
    matches!(status.len(), 2..=4)
        && status.first() == Some(&b'R')
        && status[1..].iter().all(u8::is_ascii_digit)
        && std::str::from_utf8(&status[1..])
            .ok()
            .and_then(|s| s.parse::<u8>().ok())
            .is_some_and(|n| n <= 100)
}

fn parse_rename<'a>(
    status: &[u8],
    fields: &mut impl Iterator<Item = &'a [u8]>,
) -> Result<(&'a [u8], &'a [u8]), ForjarError> {
    let bad = || ForjarError::partial("git diff-tree printed a list that cannot be read");
    let (Some(old), Some(new)) = (fields.next(), fields.next()) else {
        return Err(bad());
    };
    let valid = is_rename_status(status) && !old.is_empty() && !new.is_empty();
    valid.then_some((old, new)).ok_or_else(bad)
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
