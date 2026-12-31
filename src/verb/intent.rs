//! What each command may do, declared once per command.
//!
//! A command has the strongest intent that any of its flags can give it: `act`
//! is stronger than `serve`, so `agent` and `watch`, which can apply, both `act`.
//! Writing a file that the caller names with a flag does not count.
//! `tests/falsification_group_09/surface_intents.rs` runs the `read`
//! commands: they change no file and run no command that the config names.

/// The strongest effect a command can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Prints what it finds, or a verdict
    Read,
    /// Writes config, state, store or build files on this computer
    Write,
    /// Changes a machine or a remote service, or runs commands from the config
    Act,
    /// Runs until it is stopped, or answers another program
    Serve,
}

impl Intent {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Act => "act",
            Self::Serve => "serve",
        }
    }
}

/// One command per word; a nested command is written `noun/verb`.
const INTENTS: &[(Intent, &str)] = &[
    (
        Intent::Serve,
        "lsp mcp permission-deny rules/serve verb/serve",
    ),
    (
        Intent::Act,
        "agent apply bootstrap build cache/push canary check compliance destroy dogfood \
         drift exec explain image/comply make plan plan-compact plugin/run promote prove \
         retry-failed rollback rolling run show test trigger undo undo-destroy verify \
         watch",
    ),
    (
        Intent::Write,
        "archive/pack archive/unpack bench cache/pull convert digest dist doctor \
         environments/rollback fmt generation/gc image import import-makefile init \
         iso-export lint lock lock-archive lock-backup lock-compact lock-compact-all \
         lock-compress lock-defrag lock-gc lock-merge lock-migrate lock-normalize \
         lock-prune lock-rebase lock-rehash lock-repair lock-restore lock-rotate-keys \
         lock-sign lock-snapshot lock-tag logs merge-queue/reconcile oci-pack pin \
         plugin/build plugin/init plugin/install plugin/remove policy-install reseal \
         secrets/keygen secrets/rekey secrets/rotate snapshot/delete snapshot/restore \
         snapshot/save state-decrypt state-encrypt state-mv state-query state-rekey \
         state-rm store/gc store/sync store/verify store-import workspace/delete \
         workspace/new workspace/select",
    ),
    (
        Intent::Read,
        "agent-registry agent-sbom anomaly archive/inspect archive/verify audit bundle \
         cache/list cache/verify catalog-list cbom checkpoint codegen compare completion \
         complexity comply config-merge contracts cost-estimate cross-deps data-freshness \
         data-validate dataset-lineage diff disk/comply drift-predict env env-diff \
         environments/diff environments/history environments/list export extract facts \
         fault-inject find gate/comply gate/verify-proof generation/diff generation/list \
         graph history impact import-brownfield invariants inventory lineage lock-audit \
         lock-diff lock-export lock-history lock-info lock-integrity lock-stats \
         lock-validate lock-verify lock-verify-chain lock-verify-schema lock-verify-sig \
         merge-queue/shadow-check migrate model-card model-eval multi-apply observe \
         output parallel-apply plugin/list plugin/verify policy policy-coverage pool/plan \
         preservation privilege-analysis provenance query registry-list remediate \
         repro-proof rules/coverage rules/validate saga sbom schema score secrets/decrypt \
         secrets/encrypt secrets/view security-scan shell-growth snapshot/list sovereignty stack-diff \
         stack-graph state-backend state-list state-reconstruct status store/diff \
         store/list suggest surface template trace validate verb/call verb/list \
         verb/schema workspace/current workspace/list",
    ),
];

/// Every declared intent of one command: exactly one, or a test fails.
fn declared(path: &[&str]) -> Vec<Intent> {
    let word = path.join("/");
    let named = |list: &str| list.split_whitespace().filter(|w| *w == word).count();
    let hits = INTENTS.iter().flat_map(|(i, list)| vec![*i; named(list)]);
    hits.collect()
}

/// The declared intent of a command.
pub fn of(path: &[&str]) -> Option<Intent> {
    declared(path).first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verb::partition::partition;

    #[test]
    fn every_command_has_exactly_one_intent_and_no_row_is_stale() {
        for leaf in partition() {
            assert_eq!(declared(leaf.path).len(), 1, "{:?}", leaf.path);
        }
        let rows = INTENTS.iter().flat_map(|(_, l)| l.split_whitespace());
        assert_eq!(rows.count(), partition().len(), "a row names no command");
    }
}
