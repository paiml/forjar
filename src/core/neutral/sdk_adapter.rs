//! FJ-SERVERLESS-001 W06: typed AWS command/SDK adapter seam and fake runner.

use super::ProviderError;
use serde_json::Value;
use std::{cell::RefCell, collections::VecDeque, fmt};

/// AWS service targeted by a W06 adapter invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AwsService {
    Sqs,
    Iam,
    Logs,
}

impl AwsService {
    pub const fn as_cli_name(self) -> &'static str {
        match self {
            Self::Sqs => "sqs",
            Self::Iam => "iam",
            Self::Logs => "logs",
        }
    }
}

/// Deterministic AWS CLI/SDK command specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwsCommand {
    pub service: AwsService,
    pub operation: String,
    pub args: Vec<String>,
    pub region: Option<String>,
    pub endpoint_url: Option<String>,
}

impl AwsCommand {
    /// Build deterministic argv for execution or golden-snapshot testing.
    pub fn argv(&self) -> Vec<String> {
        let svc = self.service.as_cli_name();
        let mut out: Vec<String> = ["aws", svc, &self.operation, "--output", "json"]
            .into_iter()
            .map(String::from)
            .collect();
        if let Some(r) = &self.region {
            out.extend(["--region".into(), r.clone()]);
        }
        if let Some(u) = &self.endpoint_url {
            out.extend(["--endpoint-url".into(), u.clone()]);
        }
        out.extend(self.args.iter().cloned());
        out
    }
}

/// Raw stdout/stderr/exit status returned by an [`AwsCommandRunner`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn ok(stdout: impl Into<String>) -> Self {
        Self {
            stdout: stdout.into(),
            ..Self::default()
        }
    }
    pub fn err(status: i32, stderr: impl Into<String>) -> Self {
        Self {
            status,
            stderr: stderr.into(),
            ..Self::default()
        }
    }
}

/// Typed classification of AWS adapter failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AwsErrorKind {
    NotFound,
    AccessDenied,
    Throttled,
    Transport,
    InvalidInput,
    Decode,
    Backend,
}

impl AwsErrorKind {
    /// Whether the failure is transient and safe for idempotent retry.
    pub const fn is_retryable(self) -> bool {
        matches!(self, Self::Throttled | Self::Transport)
    }
}

/// Structured error produced by [`AwsCliAdapter`] and [`AwsCommandRunner`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwsAdapterError {
    pub kind: AwsErrorKind,
    pub service: AwsService,
    pub operation: String,
    pub resource: Option<String>,
    pub detail: String,
}

impl AwsAdapterError {
    pub fn new(kind: AwsErrorKind, service: AwsService, op: &str, msg: &str) -> Self {
        Self {
            kind,
            service,
            operation: op.into(),
            resource: None,
            detail: msg.into(),
        }
    }
    pub fn with_resource(mut self, res: Option<&str>) -> Self {
        self.resource = res.map(str::to_owned);
        self
    }
    pub const fn is_retryable(&self) -> bool {
        self.kind.is_retryable()
    }
}

impl fmt::Display for AwsAdapterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (s, o) = (self.service.as_cli_name(), &self.operation);
        write!(f, "aws {s} {o} ({:?}): {}", self.kind, self.detail)
    }
}

impl std::error::Error for AwsAdapterError {}

impl From<AwsAdapterError> for ProviderError {
    fn from(err: AwsAdapterError) -> Self {
        match err.kind {
            AwsErrorKind::NotFound => Self::NotFound(err.resource.unwrap_or(err.detail)),
            AwsErrorKind::InvalidInput => Self::InvalidResource(err.detail),
            _ => Self::Backend(err.to_string()),
        }
    }
}

/// Extract the AWS error code from standard AWS CLI stderr (`An error occurred (Code)` or `Code:`).
fn extract_aws_error_code(stderr: &str) -> Option<&str> {
    if let Some((_, rest)) = stderr.split_once("An error occurred (") {
        if let Some((code, _)) = rest.split_once(')') {
            let code = code.trim();
            if !code.is_empty() {
                return Some(code);
            }
        }
    }
    let first = stderr.trim().lines().next()?;
    let (head, _) = first.split_once(':')?;
    let tok = head.trim();
    if !tok.is_empty() && tok.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Some(tok);
    }
    None
}

/// Classify an AWS CLI/SDK stderr payload into a typed [`AwsErrorKind`].
pub fn classify_stderr(stderr: &str) -> AwsErrorKind {
    use AwsErrorKind as K;
    if let Some(code) = extract_aws_error_code(stderr) {
        let mapped = match code {
            "ResourceNotFoundException"
            | "NonExistentQueue"
            | "QueueDoesNotExist"
            | "NoSuchEntity" => Some(K::NotFound),
            "AccessDenied"
            | "AccessDeniedException"
            | "UnauthorizedOperation"
            | "ExpiredToken"
            | "ExpiredTokenException"
            | "InvalidClientTokenId" => Some(K::AccessDenied),
            "Throttling"
            | "ThrottlingException"
            | "TooManyRequestsException"
            | "RequestLimitExceeded"
            | "RequestThrottled"
            | "SlowDown" => Some(K::Throttled),
            "ServiceUnavailable"
            | "InternalFailure"
            | "RequestTimeout"
            | "RequestTimeoutException" => Some(K::Transport),
            _ => None,
        };
        if let Some(kind) = mapped {
            return kind;
        }
    }
    let net = ["Could not connect", "Connection reset", "timed out"];
    if net.iter().any(|t| stderr.contains(t)) {
        return K::Transport;
    }
    K::Backend
}

/// Hermetic command execution seam for AWS CLI/SDK adapters.
pub trait AwsCommandRunner {
    fn run(&self, cmd: &AwsCommand) -> Result<CommandOutput, AwsAdapterError>;
}

/// Deterministic in-memory runner that records commands and replays scripted fixtures.
#[derive(Debug, Default)]
pub struct FakeCommandRunner {
    recorded: RefCell<Vec<AwsCommand>>,
    responses: RefCell<VecDeque<Result<CommandOutput, AwsAdapterError>>>,
}

/// Alias emphasizing command-recording usage in contract tests.
pub type RecordingRunner = FakeCommandRunner;

impl FakeCommandRunner {
    pub fn push_output(&self, out: CommandOutput) {
        self.responses.borrow_mut().push_back(Ok(out));
    }
    pub fn push_ok_json(&self, v: &Value) {
        self.push_output(CommandOutput::ok(v.to_string()));
    }
    pub fn push_error(&self, err: AwsAdapterError) {
        self.responses.borrow_mut().push_back(Err(err));
    }
    pub fn recorded(&self) -> Vec<AwsCommand> {
        self.recorded.borrow().clone()
    }
    pub fn recorded_argvs(&self) -> Vec<Vec<String>> {
        let r = self.recorded.borrow();
        r.iter().map(AwsCommand::argv).collect()
    }
}

impl AwsCommandRunner for FakeCommandRunner {
    fn run(&self, cmd: &AwsCommand) -> Result<CommandOutput, AwsAdapterError> {
        self.recorded.borrow_mut().push(cmd.clone());
        self.responses.borrow_mut().pop_front().unwrap_or_else(|| {
            let (k, m) = (AwsErrorKind::Transport, "no scripted response remaining");
            Err(AwsAdapterError::new(k, cmd.service, &cmd.operation, m))
        })
    }
}

/// Typed AWS adapter over an [`AwsCommandRunner`] seam for SQS, IAM, and CloudWatch Logs.
#[derive(Debug, Default)]
pub struct AwsCliAdapter<R: AwsCommandRunner> {
    runner: R,
    region: Option<String>,
    endpoint_url: Option<String>,
}

fn require_arg(svc: AwsService, op: &str, val: &str) -> Result<(), AwsAdapterError> {
    if val.is_empty()
        || val.starts_with('-')
        || val.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        let (k, m) = (AwsErrorKind::InvalidInput, "invalid resource identifier");
        return Err(AwsAdapterError::new(k, svc, op, m));
    }
    Ok(())
}

impl<R: AwsCommandRunner> AwsCliAdapter<R> {
    pub fn new(runner: R) -> Self {
        Self {
            runner,
            region: None,
            endpoint_url: None,
        }
    }
    pub fn with_region(mut self, region: impl Into<String>) -> Self {
        self.region = Some(region.into());
        self
    }
    pub fn with_endpoint(mut self, url: impl Into<String>) -> Self {
        self.endpoint_url = Some(url.into());
        self
    }
    pub fn runner(&self) -> &R {
        &self.runner
    }

    fn execute_json(
        &self,
        svc: AwsService,
        op: &str,
        args: &[&str],
        res: Option<&str>,
        allow_empty: bool,
    ) -> Result<Value, AwsAdapterError> {
        let (r, e) = (self.region.clone(), self.endpoint_url.clone());
        let args = args.iter().map(|s| (*s).to_owned()).collect();
        let cmd = AwsCommand {
            service: svc,
            operation: op.into(),
            args,
            region: r,
            endpoint_url: e,
        };
        let out = self.runner.run(&cmd)?;
        if out.status != 0 {
            let k = classify_stderr(&out.stderr);
            return Err(AwsAdapterError::new(k, svc, op, out.stderr.trim()).with_resource(res));
        }
        if out.stdout.trim().is_empty() {
            if allow_empty {
                return Ok(Value::Null);
            }
            let m = "empty json stdout";
            return Err(AwsAdapterError::new(AwsErrorKind::Decode, svc, op, m).with_resource(res));
        }
        serde_json::from_str(&out.stdout).map_err(|e| {
            let m = format!("invalid json: {e}");
            AwsAdapterError::new(AwsErrorKind::Decode, svc, op, &m).with_resource(res)
        })
    }

    pub fn sqs_get_queue_attributes(&self, url: &str) -> Result<Value, AwsAdapterError> {
        require_arg(AwsService::Sqs, "get-queue-attributes", url)?;
        let a = ["--queue-url", url, "--attribute-names", "All"];
        self.execute_json(
            AwsService::Sqs,
            "get-queue-attributes",
            &a,
            Some(url),
            false,
        )
    }

    pub fn iam_get_role(&self, role: &str) -> Result<Value, AwsAdapterError> {
        require_arg(AwsService::Iam, "get-role", role)?;
        let a = ["--role-name", role];
        self.execute_json(AwsService::Iam, "get-role", &a, Some(role), false)
    }

    pub fn logs_describe_log_group(&self, name: &str) -> Result<Value, AwsAdapterError> {
        require_arg(AwsService::Logs, "describe-log-groups", name)?;
        let a = ["--log-group-name-prefix", name];
        let body = self.execute_json(
            AwsService::Logs,
            "describe-log-groups",
            &a,
            Some(name),
            false,
        )?;
        let groups = body
            .get("logGroups")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                let (k, op, m) = (AwsErrorKind::Decode, "describe-log-groups", "bad logGroups");
                AwsAdapterError::new(k, AwsService::Logs, op, m).with_resource(Some(name))
            })?;
        groups
            .iter()
            .find(|g| g["logGroupName"] == name)
            .cloned()
            .ok_or_else(|| {
                let (k, op) = (AwsErrorKind::NotFound, "describe-log-groups");
                AwsAdapterError::new(k, AwsService::Logs, op, name).with_resource(Some(name))
            })
    }

    pub fn logs_delete_log_group(&self, name: &str) -> Result<(), AwsAdapterError> {
        require_arg(AwsService::Logs, "delete-log-group", name)?;
        let a = ["--log-group-name", name];
        self.execute_json(AwsService::Logs, "delete-log-group", &a, Some(name), true)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{AwsErrorKind as K, AwsService as S, ProviderError as E, *};
    use serde_json::json;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn sqs_iam_logs_build_exact_argv_and_parse_fixtures() {
        let r = RecordingRunner::default();
        r.push_ok_json(&json!({"Attributes": {"FifoQueue": "true"}}));
        r.push_ok_json(&json!({"Role": {"RoleName": "gh-rx"}}));
        r.push_ok_json(&json!({"logGroups": [{"logGroupName": "/aws/rx", "retentionInDays": 30}]}));
        r.push_output(CommandOutput::ok(""));
        let a = AwsCliAdapter::new(r)
            .with_region("us-east-1")
            .with_endpoint("http://127.0.0.1:4566");
        let url = "https://sqs.us-east-1.amazonaws.com/1/q.fifo";
        let q = a.sqs_get_queue_attributes(url).expect("sqs");
        let role = a.iam_get_role("gh-rx").expect("iam");
        let lg = a.logs_describe_log_group("/aws/rx").expect("logs");
        a.logs_delete_log_group("/aws/rx").expect("delete");
        assert_eq!(q["Attributes"]["FifoQueue"], "true");
        assert_eq!(role["Role"]["RoleName"], "gh-rx");
        assert_eq!(lg["retentionInDays"], 30);
        let av = a.runner().recorded_argvs();
        let p = "--output json --region us-east-1 --endpoint-url http://127.0.0.1:4566";
        let want = [
            format!("aws sqs get-queue-attributes {p} --queue-url {url} --attribute-names All"),
            format!("aws iam get-role {p} --role-name gh-rx"),
            format!("aws logs describe-log-groups {p} --log-group-name-prefix /aws/rx"),
            format!("aws logs delete-log-group {p} --log-group-name /aws/rx"),
        ];
        assert_eq!(av.len(), want.len());
        for (got, exp) in av.iter().zip(want.iter()) {
            assert_eq!(*got, words(exp));
        }
    }

    #[test]
    fn error_classification_maps_not_found_vs_backend_and_retryability() {
        for (stderr, want, retry) in [
            ("ResourceNotFoundException: x", K::NotFound, false),
            ("NonExistentQueue: gone", K::NotFound, false),
            ("NoSuchEntity: missing", K::NotFound, false),
            (
                "An error occurred (AccessDenied) when calling GetRole on NoSuchEntity-role",
                K::AccessDenied,
                false,
            ),
            ("AccessDeniedException: denied", K::AccessDenied, false),
            ("ThrottlingException: slow", K::Throttled, true),
            ("RequestThrottled: slow", K::Throttled, true),
            ("RequestTimeoutException: slow", K::Transport, true),
            ("InternalFailure: transient", K::Transport, true),
            ("ClientError: Connection reset by peer", K::Transport, true),
            ("Could not connect to endpoint", K::Transport, true),
            ("InternalError: fault", K::Backend, false),
        ] {
            let k = classify_stderr(stderr);
            assert_eq!((k, k.is_retryable()), (want, retry), "{stderr}");
        }
        let r = FakeCommandRunner::default();
        r.push_output(CommandOutput::err(254, "NoSuchEntity: x"));
        r.push_output(CommandOutput::err(254, "AccessDeniedException: x"));
        r.push_output(CommandOutput::err(255, "ThrottlingException: x"));
        r.push_output(CommandOutput::ok("not-json"));
        r.push_output(CommandOutput::ok(""));
        let a = AwsCliAdapter::new(r);
        let nf = a.iam_get_role("m").expect_err("nf");
        assert_eq!(nf.kind, K::NotFound);
        assert_eq!(E::from(nf), E::NotFound("m".into()));
        let denied = a.iam_get_role("s").expect_err("d");
        assert_eq!(denied.kind, K::AccessDenied);
        assert!(matches!(E::from(denied), E::Backend(ref m) if m.contains("AccessDenied")));
        let th = a.sqs_get_queue_attributes("https://q").expect_err("th");
        assert!(th.is_retryable() && matches!(E::from(th), E::Backend(_)));
        let dec = a.iam_get_role("bad-json").expect_err("dec");
        assert_eq!((dec.kind, dec.is_retryable()), (K::Decode, false));
        let empty = a.iam_get_role("empty-read").expect_err("empty-read");
        assert_eq!((empty.kind, empty.is_retryable()), (K::Decode, false));
    }

    #[test]
    fn refuses_invalid_inputs_missing_log_group_and_empty_runner() {
        let a = AwsCliAdapter::new(FakeCommandRunner::default());
        for bad in [
            a.sqs_get_queue_attributes("  "),
            a.iam_get_role("bad\nname"),
            a.iam_get_role("--endpoint-url"),
            a.logs_describe_log_group(""),
        ] {
            let err = bad.expect_err("invalid");
            assert_eq!(err.kind, K::InvalidInput);
            assert!(matches!(E::from(err), E::InvalidResource(_)));
        }
        assert!(a.runner().recorded().is_empty());
        a.runner().push_ok_json(&json!({"logGroups": []}));
        let nf = a.logs_describe_log_group("/aws/x").expect_err("nf");
        assert_eq!(E::from(nf), E::NotFound("/aws/x".into()));
        a.runner().push_ok_json(&json!({"unexpected": 1}));
        assert_eq!(
            a.logs_describe_log_group("/aws/x").expect_err("bad").kind,
            K::Decode
        );
        let empty = a.iam_get_role("any").expect_err("empty");
        assert_eq!(empty.kind, K::Transport);
        assert!(matches!(E::from(empty), E::Backend(ref m) if m.contains("Transport")));
        let err = AwsAdapterError::new(K::Transport, S::Sqs, "op", "reset");
        a.runner().push_error(err);
        let inj = a.sqs_get_queue_attributes("https://q").expect_err("inj");
        assert!(matches!(E::from(inj), E::Backend(ref m) if m.contains("reset")));
    }
}
