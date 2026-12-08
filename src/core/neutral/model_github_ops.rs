//! FJ-SERVERLESS-001 M02: branch/PR mutation operations of [`ModelGitHub`], split out of
//! `model_github.rs` to keep that file under the file-health limit.

use super::model_github::{ModelGitHub, ModelGitHubError, ModelResult, PrState};

impl ModelGitHub {
    /// Create an additional branch ref pointing to an existing commit.
    pub fn create_branch(&mut self, repo: &str, branch: &str, sha: &str) -> ModelResult<()> {
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        if !st.commits.contains_key(sha) {
            return Err(ModelGitHubError::CommitNotFound(sha.into()));
        }
        st.refs.insert(branch.into(), sha.into());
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
        let p = st
            .prs
            .get_mut(&pr)
            .ok_or(ModelGitHubError::PrNotFound(pr))?;
        p.head_sha = new_head_sha.into();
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
        let p = st
            .prs
            .get_mut(&pr)
            .ok_or(ModelGitHubError::PrNotFound(pr))?;
        p.state = PrState::Closed;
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
        let p = st
            .prs
            .get_mut(&pr)
            .ok_or(ModelGitHubError::PrNotFound(pr))?;
        p.base_ref = new_base_ref.into();
        self.emit(
            repo,
            "pull_request.edited",
            "author",
            format!("#{pr}:{new_base_ref}"),
        );
        Ok(())
    }
}
