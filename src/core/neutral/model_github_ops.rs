//! FJ-SERVERLESS-001 M02: branch/PR mutation operations of [`ModelGitHub`], split out of
//! `model_github.rs` to keep that file under the file-health limit.

use super::model_github::{
    is_descendant, ModelCommit, ModelGitHub, ModelGitHubError, ModelPr, ModelResult, PrState,
    RepoState,
};

/// Look up a PR that may still be mutated: closed and merged PRs are refused.
fn open_pr_mut(st: &mut RepoState, pr: u64) -> ModelResult<&mut ModelPr> {
    let p = st
        .prs
        .get_mut(&pr)
        .ok_or(ModelGitHubError::PrNotFound(pr))?;
    if p.state != PrState::Open {
        return Err(ModelGitHubError::PrNotOpen { pr, state: p.state });
    }
    Ok(p)
}

/// Refuse to merge `pr` into `reference` at `new_sha` unless it is open, targets `reference`,
/// and its head is part of `new_sha`'s history.
fn check_mergeable(st: &RepoState, reference: &str, new_sha: &str, pr: u64) -> ModelResult<()> {
    let p = st.prs.get(&pr).ok_or(ModelGitHubError::PrNotFound(pr))?;
    if p.state != PrState::Open {
        return Err(ModelGitHubError::PrNotOpen { pr, state: p.state });
    }
    if p.base_ref != reference {
        return Err(ModelGitHubError::InvalidInput(format!(
            "PR #{pr} targets '{}', not '{reference}'",
            p.base_ref
        )));
    }
    if !is_descendant(&st.commits, &p.head_sha, new_sha) {
        return Err(ModelGitHubError::InvalidInput(format!(
            "PR #{pr} head {} is not contained in {new_sha}",
            p.head_sha
        )));
    }
    Ok(())
}

/// A compare-and-swap ref update: move `reference` from `expected_parent` to `new_sha`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CasUpdate<'a> {
    pub reference: &'a str,
    pub expected_parent: &'a str,
    pub new_sha: &'a str,
}

impl ModelGitHub {
    /// Create a new branch ref at an existing commit with the App token and emit `create`.
    /// An existing ref is refused: moving one goes through `fast_forward_ref` (token + CAS).
    pub fn create_branch(
        &mut self,
        token: &str,
        repo: &str,
        branch: &str,
        sha: &str,
    ) -> ModelResult<()> {
        self.require_token(token)?;
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        if !st.commits.contains_key(sha) {
            return Err(ModelGitHubError::CommitNotFound(sha.into()));
        }
        if st.refs.contains_key(branch) {
            return Err(ModelGitHubError::RefExists(branch.into()));
        }
        st.refs.insert(branch.into(), sha.into());
        self.emit(repo, "create", "merge-app", format!("{branch}:{sha}"));
        Ok(())
    }

    /// Record a two-parent merge commit of `merged` into `parent_sha`. The SHA is content
    /// addressed over (parents, message), like a merge made with a fixed author and date: the
    /// same inputs always give the same SHA, and different parents never do.
    pub fn create_merge_commit(
        &mut self,
        repo: &str,
        parent_sha: &str,
        merged: &str,
        msg: &str,
    ) -> ModelResult<String> {
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        for sha in [parent_sha, merged] {
            if !st.commits.contains_key(sha) {
                return Err(ModelGitHubError::CommitNotFound(sha.into()));
            }
        }
        if parent_sha == merged {
            return Err(ModelGitHubError::InvalidInput(format!(
                "merge of {merged} into itself"
            )));
        }
        let key = format!("merge\0{repo}\0{parent_sha}\0{merged}\0{msg}");
        let sha = blake3::hash(key.as_bytes()).to_hex()[..12].to_string();
        st.commits
            .entry(sha.clone())
            .or_insert_with(|| ModelCommit {
                sha: sha.clone(),
                parent: Some(parent_sha.into()),
                merge_parent: Some(merged.into()),
                message: msg.into(),
            });
        Ok(sha)
    }

    /// Fast-forward `cas.reference` to `cas.new_sha` (App token, CAS on `cas.expected_parent`)
    /// and mark every PR in `prs` merged, as one step. Every PR must be open, target the ref and
    /// have its head inside `new_sha`'s history; if any check fails nothing changes. Emits
    /// `push`, then `pull_request.closed` (`#{pr}:merged:{new_sha}`) per PR.
    pub fn fast_forward_merging_prs(
        &mut self,
        token: &str,
        repo: &str,
        cas: &CasUpdate<'_>,
        prs: &[u64],
    ) -> ModelResult<()> {
        let CasUpdate {
            reference,
            expected_parent,
            new_sha,
        } = *cas;
        self.require_token(token)?;
        let st = self
            .repos
            .get(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        let mut seen = std::collections::BTreeSet::new();
        for &pr in prs {
            if !seen.insert(pr) {
                return Err(ModelGitHubError::InvalidInput(format!(
                    "PR #{pr} listed twice"
                )));
            }
            check_mergeable(st, reference, new_sha, pr)?;
        }
        self.fast_forward_ref(token, repo, reference, expected_parent, new_sha)?;
        for &pr in prs {
            if let Some(st) = self.repos.get_mut(repo) {
                if let Some(p) = st.prs.get_mut(&pr) {
                    p.state = PrState::Merged;
                }
            }
            let subject = format!("#{pr}:merged:{new_sha}");
            self.emit(repo, "pull_request.closed", "merge-app", subject);
        }
        Ok(())
    }

    /// Update an open PR's head SHA and emit `pull_request.synchronize` (used by M04/M07 C-18).
    pub fn update_pr_head(&mut self, repo: &str, pr: u64, new_head_sha: &str) -> ModelResult<()> {
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        if !st.commits.contains_key(new_head_sha) {
            return Err(ModelGitHubError::CommitNotFound(new_head_sha.into()));
        }
        open_pr_mut(st, pr)?.head_sha = new_head_sha.into();
        self.emit(
            repo,
            "pull_request.synchronize",
            "author",
            format!("#{pr}:{new_head_sha}"),
        );
        Ok(())
    }

    /// Close an open PR and emit `pull_request.closed`.
    pub fn close_pr(&mut self, repo: &str, pr: u64) -> ModelResult<()> {
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        open_pr_mut(st, pr)?.state = PrState::Closed;
        self.emit(repo, "pull_request.closed", "author", format!("#{pr}"));
        Ok(())
    }

    /// Retarget an open PR's base ref (fails if `new_base_ref` does not exist).
    pub fn retarget_pr(&mut self, repo: &str, pr: u64, new_base_ref: &str) -> ModelResult<()> {
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        if !st.refs.contains_key(new_base_ref) {
            return Err(ModelGitHubError::RefNotFound(new_base_ref.into()));
        }
        open_pr_mut(st, pr)?.base_ref = new_base_ref.into();
        self.emit(
            repo,
            "pull_request.edited",
            "author",
            format!("#{pr}:{new_base_ref}"),
        );
        Ok(())
    }

    /// Remove a label from an open PR; emits `pull_request.unlabeled` only when the label existed.
    pub fn remove_label(
        &mut self,
        repo: &str,
        pr: u64,
        label: &str,
        actor: &str,
    ) -> ModelResult<()> {
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        if open_pr_mut(st, pr)?.labels.remove(label) {
            self.emit(
                repo,
                "pull_request.unlabeled",
                actor,
                format!("#{pr}:{label}"),
            );
        }
        Ok(())
    }

    /// List open PRs in `repo` in deterministic ascending PR-number order (backed by `BTreeMap`).
    pub fn list_open_prs(&self, repo: &str) -> ModelResult<Vec<&ModelPr>> {
        let st = self
            .repos
            .get(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        Ok(st
            .prs
            .values()
            .filter(|p| p.state == PrState::Open)
            .collect())
    }
}
