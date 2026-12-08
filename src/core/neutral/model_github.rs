//! FJ-SERVERLESS-001 M02: deterministic in-memory GitHub model for merge-queue testing
//! (refs with App-token CAS fast-forward, commits, PRs, check runs, and webhook event log).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Typed error taxonomy for [`ModelGitHub`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelGitHubError {
    Unauthorized(String),
    RepoNotFound(String),
    RefNotFound(String),
    CommitNotFound(String),
    PrNotFound(u64),
    CasMismatch {
        reference: String,
        expected: String,
        actual: String,
    },
    NonFastForward {
        reference: String,
        parent: String,
        target: String,
    },
    InvalidInput(String),
}

impl fmt::Display for ModelGitHubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized(m) => write!(f, "unauthorized GitHub App token: {m}"),
            Self::RepoNotFound(r) => write!(f, "repo '{r}' not found"),
            Self::RefNotFound(r) => write!(f, "ref '{r}' not found"),
            Self::CommitNotFound(s) => write!(f, "commit '{s}' not found"),
            Self::PrNotFound(n) => write!(f, "PR #{n} not found"),
            Self::CasMismatch {
                reference,
                expected,
                actual,
            } => {
                write!(
                    f,
                    "CAS mismatch on '{reference}': expected {expected}, actual {actual}"
                )
            }
            Self::NonFastForward {
                reference,
                parent,
                target,
            } => {
                write!(
                    f,
                    "non-fast-forward on '{reference}': {target} does not descend from {parent}"
                )
            }
            Self::InvalidInput(m) => write!(f, "invalid GitHub model input: {m}"),
        }
    }
}

impl std::error::Error for ModelGitHubError {}
pub type ModelResult<T> = Result<T, ModelGitHubError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckConclusion {
    Pending,
    Success,
    Failure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrState {
    Open,
    Merged,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCommit {
    pub sha: String,
    pub parent: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPr {
    pub number: u64,
    pub title: String,
    pub head_sha: String,
    pub base_ref: String,
    pub state: PrState,
    pub labels: BTreeSet<String>,
    pub approved_by: BTreeSet<String>,
    pub pmat_ticket: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelEvent {
    pub seq: u64,
    pub repo: String,
    pub kind: String,
    pub actor: String,
    pub subject: String,
}

#[derive(Debug, Default, Clone)]
struct RepoState {
    refs: BTreeMap<String, String>,
    commits: BTreeMap<String, ModelCommit>,
    prs: BTreeMap<u64, ModelPr>,
    checks: BTreeMap<(String, String), CheckConclusion>,
    next_pr: u64,
    next_commit: u64,
}

fn is_descendant<'a>(
    commits: &'a BTreeMap<String, ModelCommit>,
    ancestor: &str,
    mut cur: &'a str,
) -> bool {
    if cur == ancestor {
        return true;
    }
    let mut visited = BTreeSet::new();
    while let Some(parent) = commits.get(cur).and_then(|c| c.parent.as_deref()) {
        if parent == ancestor {
            return true;
        }
        if !visited.insert(parent) {
            break;
        }
        cur = parent;
    }
    false
}

/// Deterministic in-memory GitHub model for merge-queue M03–M10 tests (`app_token` redacted).
#[derive(Clone)]
pub struct ModelGitHub {
    app_token: String,
    repos: BTreeMap<String, RepoState>,
    events: Vec<ModelEvent>,
}

impl fmt::Debug for ModelGitHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelGitHub")
            .field("app_token", &"<redacted>")
            .field("repos", &self.repos.keys().collect::<Vec<_>>())
            .field("events_len", &self.events.len())
            .finish()
    }
}

impl ModelGitHub {
    /// Construct a model gated by `app_token` (must be non-empty).
    pub fn new(app_token: impl Into<String>) -> ModelResult<Self> {
        let app_token = app_token.into();
        if app_token.trim().is_empty() {
            return Err(ModelGitHubError::InvalidInput("empty app_token".into()));
        }
        Ok(Self {
            app_token,
            repos: BTreeMap::new(),
            events: Vec::new(),
        })
    }

    fn require_token(&self, token: &str) -> ModelResult<()> {
        if token == self.app_token {
            Ok(())
        } else {
            Err(ModelGitHubError::Unauthorized("token mismatch".into()))
        }
    }

    fn emit(&mut self, repo: &str, kind: &str, actor: &str, subject: String) {
        let seq = self.events.len() as u64 + 1;
        self.events.push(ModelEvent {
            seq,
            repo: repo.into(),
            kind: kind.into(),
            actor: actor.into(),
            subject,
        });
    }

    /// Initialize a repository with an initial commit on `default_branch` (fails if repo exists).
    pub fn init_repo(
        &mut self,
        repo: &str,
        default_branch: &str,
        init_sha: &str,
    ) -> ModelResult<()> {
        if repo.trim().is_empty() || default_branch.trim().is_empty() || init_sha.trim().is_empty()
        {
            return Err(ModelGitHubError::InvalidInput(
                "empty repo/branch/sha".into(),
            ));
        }
        if self.repos.contains_key(repo) {
            return Err(ModelGitHubError::InvalidInput(format!(
                "repo '{repo}' already initialized"
            )));
        }
        let mut st = RepoState {
            next_pr: 1,
            ..Default::default()
        };
        st.commits.insert(
            init_sha.into(),
            ModelCommit {
                sha: init_sha.into(),
                parent: None,
                message: "init".into(),
            },
        );
        st.refs.insert(default_branch.into(), init_sha.into());
        self.repos.insert(repo.into(), st);
        Ok(())
    }

    /// Record a commit descending from `parent_sha` and return its deterministic SHA.
    pub fn create_commit(
        &mut self,
        repo: &str,
        parent_sha: &str,
        msg: &str,
    ) -> ModelResult<String> {
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        if !st.commits.contains_key(parent_sha) {
            return Err(ModelGitHubError::CommitNotFound(parent_sha.into()));
        }
        st.next_commit += 1;
        let seq = st.next_commit;
        let sha = blake3::hash(format!("{repo}\0{parent_sha}\0{seq}\0{msg}").as_bytes()).to_hex()
            [..12]
            .to_string();
        st.commits.insert(
            sha.clone(),
            ModelCommit {
                sha: sha.clone(),
                parent: Some(parent_sha.into()),
                message: msg.into(),
            },
        );
        Ok(sha)
    }

    /// Open a pull request against `base_ref` and emit `pull_request.opened`.
    pub fn open_pr(
        &mut self,
        repo: &str,
        title: &str,
        head_sha: &str,
        base_ref: &str,
        pmat_ticket: Option<&str>,
    ) -> ModelResult<u64> {
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        if !st.refs.contains_key(base_ref) {
            return Err(ModelGitHubError::RefNotFound(base_ref.into()));
        }
        if !st.commits.contains_key(head_sha) {
            return Err(ModelGitHubError::CommitNotFound(head_sha.into()));
        }
        let num = st.next_pr;
        st.next_pr += 1;
        st.prs.insert(
            num,
            ModelPr {
                number: num,
                title: title.into(),
                head_sha: head_sha.into(),
                base_ref: base_ref.into(),
                state: PrState::Open,
                labels: BTreeSet::new(),
                approved_by: BTreeSet::new(),
                pmat_ticket: pmat_ticket.map(str::to_owned),
            },
        );
        self.emit(repo, "pull_request.opened", "author", format!("#{num}"));
        Ok(num)
    }

    /// Label an open PR and record the actor (used by N22 hotfix-actor checks).
    pub fn add_label(&mut self, repo: &str, pr: u64, label: &str, actor: &str) -> ModelResult<()> {
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        let p = st
            .prs
            .get_mut(&pr)
            .ok_or(ModelGitHubError::PrNotFound(pr))?;
        if p.labels.insert(label.into()) {
            self.emit(
                repo,
                "pull_request.labeled",
                actor,
                format!("#{pr}:{label}"),
            );
        }
        Ok(())
    }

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

    /// Record a check-run conclusion for an existing commit `(sha, check_name)`.
    pub fn set_check(
        &mut self,
        repo: &str,
        sha: &str,
        check_name: &str,
        conclusion: CheckConclusion,
    ) -> ModelResult<()> {
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        if !st.commits.contains_key(sha) {
            return Err(ModelGitHubError::CommitNotFound(sha.into()));
        }
        st.checks
            .insert((sha.into(), check_name.into()), conclusion);
        let ev = if conclusion == CheckConclusion::Pending {
            "check_run.created"
        } else {
            "check_run.completed"
        };
        self.emit(repo, ev, "ci", format!("{sha}:{check_name}:{conclusion:?}"));
        Ok(())
    }

    /// Fast-forward `reference` from `expected_parent` to descendant `new_sha` using the App token.
    pub fn fast_forward_ref(
        &mut self,
        token: &str,
        repo: &str,
        reference: &str,
        expected_parent: &str,
        new_sha: &str,
    ) -> ModelResult<()> {
        self.require_token(token)?;
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        let cur = st
            .refs
            .get(reference)
            .cloned()
            .ok_or_else(|| ModelGitHubError::RefNotFound(reference.into()))?;
        if cur != expected_parent {
            return Err(ModelGitHubError::CasMismatch {
                reference: reference.into(),
                expected: expected_parent.into(),
                actual: cur,
            });
        }
        if cur == new_sha {
            return Ok(());
        }
        if !st.commits.contains_key(new_sha) {
            return Err(ModelGitHubError::CommitNotFound(new_sha.into()));
        }
        if !is_descendant(&st.commits, expected_parent, new_sha) {
            return Err(ModelGitHubError::NonFastForward {
                reference: reference.into(),
                parent: expected_parent.into(),
                target: new_sha.into(),
            });
        }
        st.refs.insert(reference.into(), new_sha.into());
        self.emit(repo, "push", "merge-app", format!("{reference}:{new_sha}"));
        Ok(())
    }

    pub fn get_pr(&self, repo: &str, pr: u64) -> ModelResult<&ModelPr> {
        let st = self
            .repos
            .get(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        st.prs.get(&pr).ok_or(ModelGitHubError::PrNotFound(pr))
    }

    pub fn get_ref(&self, repo: &str, reference: &str) -> ModelResult<&str> {
        let st = self
            .repos
            .get(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        st.refs
            .get(reference)
            .map(String::as_str)
            .ok_or_else(|| ModelGitHubError::RefNotFound(reference.into()))
    }

    /// Look up a recorded commit (sha, parent, message) so callers can walk a chain.
    pub fn get_commit(&self, repo: &str, sha: &str) -> ModelResult<&ModelCommit> {
        let st = self
            .repos
            .get(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        st.commits
            .get(sha)
            .ok_or_else(|| ModelGitHubError::CommitNotFound(sha.into()))
    }

    pub fn get_check(&self, repo: &str, sha: &str, check_name: &str) -> Option<CheckConclusion> {
        self.repos
            .get(repo)?
            .checks
            .get(&(sha.into(), check_name.into()))
            .copied()
    }

    pub fn events(&self) -> &[ModelEvent] {
        &self.events
    }
}

#[cfg(test)]
#[path = "model_github_tests.rs"]
mod tests;
