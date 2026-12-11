//! Resource enums: ResourceType and MachineTarget.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Resource type enum.
///
/// ```
/// use forjar::core::types::ResourceType;
/// assert_eq!(ResourceType::Package.to_string(), "package");
/// assert_eq!(ResourceType::default(), ResourceType::Package);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResourceType {
    /// System package (apt, cargo, uv).
    #[default]
    Package,
    /// File or directory.
    File,
    /// Systemd service unit.
    Service,
    /// Filesystem mount point.
    Mount,
    /// Unix user account.
    User,
    /// Docker container.
    Docker,
    /// Pepita namespace-isolated process.
    Pepita,
    /// Network/firewall rule.
    Network,
    /// Cron scheduled job.
    Cron,
    /// Nested recipe inclusion.
    Recipe,
    /// FJ-240: ML model resource type.
    Model,
    /// FJ-241: GPU hardware resource type.
    Gpu,
    /// ALB-027: Pipeline task resource type.
    Task,
    /// FJ-2402: WASM bundle for presentar app deployment.
    WasmBundle,
    /// FJ-2101: OCI container image resource.
    Image,
    /// FJ-33: Cross-compile build→deploy pipeline.
    Build,
    /// FJ-34: GitHub Release binary installation.
    GithubRelease,
    /// FJ-35: DNS/DHCP-independent fleet overlay interface (static secondary IP
    /// + self-heal service/timer/dispatcher).
    OverlayInterface,
    /// FJ-36: Filesystem disk budget — watermarks + reclaim reaper + drift.
    DiskBudget,
    /// FJ-37: Verified offsite backup sync (rclone remote + checksum proof).
    BackupSync,
    /// FJ-38: NAS archival — declared directories moved and originals deleted
    /// only after the copy is proven identical.
    NasArchive,
    /// forjar#847: delete files older than `max_age` under a declared path.
    TmpReaper,
    /// FJ-861: one declared cloud spot instance (inert until gated).
    CloudInstance,
    /// PMAT-1242: one declared private S3 bucket (check asks AWS, never the lock).
    S3Bucket,
    /// FJ-SERVERLESS-001 W05: one declared IAM role (aws CLI; declaration only in W05a).
    IamRole,
    /// W04: one SQS queue (check asks AWS, never the lock).
    SqsQueue,
    /// FJ-SERVERLESS-001 W08: one AWS Lambda function.
    LambdaFunction,
    /// FJ-SERVERLESS-001 W08d: one AWS Lambda Function URL.
    LambdaUrl,
    /// #1266: one fleet AMI baked from a stock base (declaration only in slice 1).
    AmiBake,
    /// forjar#1262: one EC2 spot box running GitHub runner seats from a pinned image.
    Ec2SpotSeat,
    /// FJ-SERVERLESS-001 W01: neutral serverless function (provider-agnostic).
    Function,
    /// FJ-SERVERLESS-001 W01: neutral message queue (provider-agnostic).
    Queue,
    /// FJ-SERVERLESS-001 W01: neutral workflow (provider-agnostic).
    Workflow,
    /// FJ-SERVERLESS-001 W01: neutral service identity (provider-agnostic).
    ServiceIdentity,
    /// FJ-SERVERLESS-001 W01: neutral log sink (provider-agnostic).
    LogSink,
    /// A check that measures and reports a verdict; not a convergence resource.
    Gate,
    /// #1923: a work step that changes something; must be guarded by a gate.
    Action,
}

impl fmt::Display for ResourceType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Package => write!(f, "package"),
            Self::File => write!(f, "file"),
            Self::Service => write!(f, "service"),
            Self::Mount => write!(f, "mount"),
            Self::User => write!(f, "user"),
            Self::Docker => write!(f, "docker"),
            Self::Pepita => write!(f, "pepita"),
            Self::Network => write!(f, "network"),
            Self::Cron => write!(f, "cron"),
            Self::Recipe => write!(f, "recipe"),
            Self::Model => write!(f, "model"),
            Self::Gpu => write!(f, "gpu"),
            Self::Task => write!(f, "task"),
            Self::WasmBundle => write!(f, "wasm_bundle"),
            Self::Image => write!(f, "image"),
            Self::Build => write!(f, "build"),
            Self::GithubRelease => write!(f, "github_release"),
            Self::OverlayInterface => write!(f, "overlay_interface"),
            Self::DiskBudget => write!(f, "disk_budget"),
            Self::BackupSync => write!(f, "backup_sync"),
            Self::NasArchive => write!(f, "nas_archive"),
            Self::TmpReaper => write!(f, "tmp_reaper"),
            Self::CloudInstance => write!(f, "cloud_instance"),
            Self::S3Bucket => write!(f, "s3_bucket"),
            Self::IamRole => write!(f, "iam_role"),
            Self::SqsQueue => write!(f, "sqs_queue"),
            Self::LambdaFunction => write!(f, "lambda_function"),
            Self::LambdaUrl => write!(f, "lambda_url"),
            Self::AmiBake => write!(f, "ami_bake"),
            Self::Ec2SpotSeat => write!(f, "ec2_spot_seat"),
            Self::Function => write!(f, "function"),
            Self::Queue => write!(f, "queue"),
            Self::Workflow => write!(f, "workflow"),
            Self::ServiceIdentity => write!(f, "service_identity"),
            Self::LogSink => write!(f, "log_sink"),
            Self::Gate => write!(f, "gate"),
            Self::Action => write!(f, "action"),
        }
    }
}

/// Machine target — single machine or multiple.
///
/// # Examples
///
/// ```
/// use forjar::core::types::MachineTarget;
///
/// let single = MachineTarget::Single("web".to_string());
/// assert_eq!(single.to_vec(), vec!["web"]);
/// assert_eq!(single.to_string(), "web");
///
/// let multi = MachineTarget::Multiple(vec!["web".into(), "db".into()]);
/// assert_eq!(multi.to_vec(), vec!["web", "db"]);
/// assert_eq!(multi.to_string(), "[web, db]");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MachineTarget {
    /// A single machine name.
    Single(String),
    /// Multiple machine names.
    Multiple(Vec<String>),
}

impl Default for MachineTarget {
    fn default() -> Self {
        Self::Single("localhost".to_string())
    }
}

impl fmt::Display for MachineTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Single(s) => write!(f, "{s}"),
            Self::Multiple(v) => write!(f, "[{}]", v.join(", ")),
        }
    }
}

impl MachineTarget {
    /// Expand to a list of machine names (allocates).
    pub fn to_vec(&self) -> Vec<String> {
        match self {
            Self::Single(s) => vec![s.clone()],
            Self::Multiple(v) => v.clone(),
        }
    }

    /// Iterate machine names without allocating.
    pub fn iter(&self) -> MachineTargetIter<'_> {
        match self {
            Self::Single(s) => MachineTargetIter::Single(std::iter::once(s.as_str())),
            Self::Multiple(v) => MachineTargetIter::Multiple(v.iter()),
        }
    }

    /// Number of machines targeted.
    pub fn len(&self) -> usize {
        match self {
            Self::Single(_) => 1,
            Self::Multiple(v) => v.len(),
        }
    }

    /// Whether the target list is empty (always false for valid configs).
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Single(_) => false,
            Self::Multiple(v) => v.is_empty(),
        }
    }
}

/// Zero-allocation iterator over machine names.
pub enum MachineTargetIter<'a> {
    Single(std::iter::Once<&'a str>),
    Multiple(std::slice::Iter<'a, String>),
}

impl<'a> Iterator for MachineTargetIter<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Single(it) => it.next(),
            Self::Multiple(it) => it.next().map(String::as_str),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Single(it) => it.size_hint(),
            Self::Multiple(it) => it.size_hint(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resource_type_display_all_variants() {
        let cases = [
            (ResourceType::Package, "package"),
            (ResourceType::File, "file"),
            (ResourceType::Service, "service"),
            (ResourceType::Mount, "mount"),
            (ResourceType::User, "user"),
            (ResourceType::Docker, "docker"),
            (ResourceType::Pepita, "pepita"),
            (ResourceType::Network, "network"),
            (ResourceType::Cron, "cron"),
            (ResourceType::Recipe, "recipe"),
            (ResourceType::Model, "model"),
            (ResourceType::Gpu, "gpu"),
            (ResourceType::Task, "task"),
            (ResourceType::WasmBundle, "wasm_bundle"),
            (ResourceType::Image, "image"),
            (ResourceType::Build, "build"),
            (ResourceType::GithubRelease, "github_release"),
            (ResourceType::OverlayInterface, "overlay_interface"),
            (ResourceType::DiskBudget, "disk_budget"),
            (ResourceType::NasArchive, "nas_archive"),
            (ResourceType::BackupSync, "backup_sync"),
            (ResourceType::TmpReaper, "tmp_reaper"),
            (ResourceType::CloudInstance, "cloud_instance"),
            (ResourceType::S3Bucket, "s3_bucket"),
            (ResourceType::IamRole, "iam_role"),
            (ResourceType::SqsQueue, "sqs_queue"),
            (ResourceType::LambdaFunction, "lambda_function"),
            (ResourceType::LambdaUrl, "lambda_url"),
            (ResourceType::AmiBake, "ami_bake"),
            (ResourceType::Ec2SpotSeat, "ec2_spot_seat"),
            (ResourceType::Function, "function"),
            (ResourceType::Queue, "queue"),
            (ResourceType::Workflow, "workflow"),
            (ResourceType::ServiceIdentity, "service_identity"),
            (ResourceType::LogSink, "log_sink"),
            (ResourceType::Gate, "gate"),
            (ResourceType::Action, "action"),
        ];
        for (variant, expected) in &cases {
            assert_eq!(variant.to_string(), *expected);
        }
    }

    #[test]
    fn test_neutral_serverless_variants_serde_roundtrip() {
        for (yaml, expected) in [
            ("function", ResourceType::Function),
            ("queue", ResourceType::Queue),
            ("workflow", ResourceType::Workflow),
            ("service_identity", ResourceType::ServiceIdentity),
            ("log_sink", ResourceType::LogSink),
            ("gate", ResourceType::Gate),
        ] {
            let rt: ResourceType = serde_yaml_ng::from_str(yaml).unwrap();
            assert_eq!(rt, expected);
            assert_eq!(serde_yaml_ng::to_string(&rt).unwrap().trim(), yaml);
        }
    }

    #[test]
    fn test_resource_type_default() {
        assert_eq!(ResourceType::default(), ResourceType::Package);
    }

    #[test]
    fn test_resource_type_serde_roundtrip() {
        let yaml = "\"file\"";
        let rt: ResourceType = serde_yaml_ng::from_str(yaml).unwrap();
        assert_eq!(rt, ResourceType::File);
        let serialized = serde_yaml_ng::to_string(&rt).unwrap();
        assert!(serialized.trim() == "file");
    }

    #[test]
    fn test_machine_target_single() {
        let t = MachineTarget::Single("web".to_string());
        assert_eq!(t.to_string(), "web");
        assert_eq!(t.to_vec(), vec!["web"]);
    }

    #[test]
    fn test_machine_target_multiple() {
        let t = MachineTarget::Multiple(vec!["a".into(), "b".into()]);
        assert_eq!(t.to_string(), "[a, b]");
        assert_eq!(t.to_vec(), vec!["a", "b"]);
    }

    #[test]
    fn test_machine_target_default() {
        let d = MachineTarget::default();
        assert_eq!(d.to_vec(), vec!["localhost"]);
    }
}
