//! FJ-SERVERLESS-001 M02: deterministic in-memory GitHub model for merge-queue testing
//! (refs with CAS fast-forward, PRs, required checks, webhook event log, and fake App token).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Typed error taxonomy for [`ModelGitHub`] operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelGitHubError {
    Unauthorized(String),
    RepoNotFound(String),
    RefNotFound(String),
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
            Self::PrNotFound(n) => write!(f, "PR #{n} not found"),
            Self::CasMismatch {
                reference,
                expected,
                actual,
            } => write!(
                f,
                "CAS mismatch on '{reference}': expected {expected}, actual {actual}"
            ),
            Self::NonFastForward {
                reference,
                parent,
                target,
            } => write!(
                f,
                "non-fast-forward on '{reference}': {target} does not descend from {parent}"
            ),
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
}

/// Deterministic in-memory GitHub model for merge-queue M03–M10 tests.
#[derive(Debug, Clone)]
pub struct ModelGitHub {
    app_token: String,
    repos: BTreeMap<String, RepoState>,
    events: Vec<ModelEvent>,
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

    /// Initialize a repository with an initial commit on `default_branch` (e.g. `main`).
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
            return Err(ModelGitHubError::RefNotFound(parent_sha.into()));
        }
        let sha = blake3::hash(format!("{repo}\0{parent_sha}\0{msg}").as_bytes())
            .to_hex()
            .to_string()[..12]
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

    /// Open a pull request against `base_ref` and emit a `pull_request.opened` event.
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

    /// Label a PR and record the actor (used by N22 hotfix-actor checks).
    pub fn add_label(&mut self, repo: &str, pr: u64, label: &str, actor: &str) -> ModelResult<()> {
        let st = self
            .repos
            .get_mut(repo)
            .ok_or_else(|| ModelGitHubError::RepoNotFound(repo.into()))?;
        let p = st
            .prs
            .get_mut(&pr)
            .ok_or(ModelGitHubError::PrNotFound(pr))?;
        p.labels.insert(label.into());
        self.emit(
            repo,
            "pull_request.labeled",
            actor,
            format!("#{pr}:{label}"),
        );
        Ok(())
    }

    /// Record a check-run conclusion for `(sha, check_name)`.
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
        st.checks
            .insert((sha.into(), check_name.into()), conclusion);
        self.emit(
            repo,
            "check_run.completed",
            "ci",
            format!("{sha}:{check_name}:{conclusion:?}"),
        );
        Ok(())
    }

    /// Fast-forward `reference` from `expected_parent` to `new_sha` using the App token (C-14 CAS).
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
        let target = st
            .commits
            .get(new_sha)
            .ok_or_else(|| ModelGitHubError::RefNotFound(new_sha.into()))?;
        if target.parent.as_deref() != Some(expected_parent) {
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
mod tests {
    use super::{CheckConclusion as C, ModelGitHubError as E, *};

    #[test]
    fn model_github_cas_fast_forward_prs_checks_and_events() {
        assert!(matches!(ModelGitHub::new(""), Err(E::InvalidInput(_))));
        let mut gh = ModelGitHub::new("app-tok").expect("gh");
        gh.init_repo("paiml/forjar", "main", "000000000000")
            .expect("init");
        let batch = gh
            .create_commit("paiml/forjar", "000000000000", "batch-1")
            .expect("c");
        let pr = gh
            .open_pr("paiml/forjar", "feat: x", &batch, "main", Some("#1579"))
            .expect("pr");
        gh.add_label("paiml/forjar", pr, "hotfix", "arbiter-cop")
            .expect("lbl");
        gh.set_check("paiml/forjar", &batch, "gate", C::Success)
            .expect("chk");
        assert_eq!(
            gh.get_check("paiml/forjar", &batch, "gate"),
            Some(C::Success)
        );
        // Wrong token refused
        assert!(matches!(
            gh.fast_forward_ref("bad", "paiml/forjar", "main", "000000000000", &batch),
            Err(E::Unauthorized(_))
        ));
        // CAS mismatch refused
        assert!(matches!(
            gh.fast_forward_ref("app-tok", "paiml/forjar", "main", "stale", &batch),
            Err(E::CasMismatch { .. })
        ));
        // Non-fast-forward (unrelated commit) refused
        let other = gh
            .create_commit("paiml/forjar", &batch, "child-2")
            .expect("c2");
        assert!(matches!(
            gh.fast_forward_ref("app-tok", "paiml/forjar", "main", "000000000000", &other),
            Err(E::NonFastForward { .. })
        ));
        // Valid CAS fast-forward succeeds & emits push event
        gh.fast_forward_ref("app-tok", "paiml/forjar", "main", "000000000000", &batch)
            .expect("ff");
        assert_eq!(gh.get_ref("paiml/forjar", "main").expect("ref"), batch);
        assert_eq!(gh.events().len(), 4);
        assert_eq!(gh.events()[3].kind, "push");
        let errs = [
            E::Unauthorized("a".into()),
            E::RepoNotFound("b".into()),
            E::RefNotFound("c".into()),
            E::PrNotFound(1),
            E::CasMismatch {
                reference: "m".into(),
                expected: "a".into(),
                actual: "b".into(),
            },
            E::NonFastForward {
                reference: "m".into(),
                parent: "a".into(),
                target: "b".into(),
            },
            E::InvalidInput("d".into()),
        ];
        assert!(errs.iter().all(|e| !e.to_string().is_empty()));
    }
}
