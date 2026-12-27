//! The verdict of a `comply` command, and its exit code (#1558).

use crate::core::error::ForjarError;

/// Ordered by what decides when several rules are put together: a rule that
/// failed outranks one without a verdict, and a broken contract outranks both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    /// Exit 0: measured, and nothing was found
    Pass,
    /// Exit 2: it could not be measured, which is never a pass
    NoVerdict,
    /// Exit 1: measured, and something was found
    Fail,
    /// Exit 3: forjar broke its own promise, so no result can be trusted
    Broken,
}

impl Verdict {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::NoVerdict => "no_verdict",
            Self::Fail => "fail",
            Self::Broken => "contract_broken",
        }
    }

    /// The verdict of many: the strongest one. Nothing measured is no verdict.
    pub fn of_all(each: impl Iterator<Item = Self>) -> Self {
        each.max().unwrap_or(Self::NoVerdict)
    }

    /// `Ok` for a pass, else an error whose exit code is the verdict's.
    pub fn into_result(self, message: String) -> Result<(), ForjarError> {
        match self {
            Self::Pass => Ok(()),
            Self::Fail => Err(ForjarError::other(message)),
            Self::NoVerdict => Err(ForjarError::partial(message)),
            Self::Broken => Err(ForjarError::validation(message)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_verdict_has_its_exit_code_and_only_a_pass_exits_zero() {
        let code = |v: Verdict| {
            v.into_result(String::new())
                .map_or_else(|e| e.exit_code(), |()| 0)
        };
        let all = [
            Verdict::Pass,
            Verdict::Fail,
            Verdict::NoVerdict,
            Verdict::Broken,
        ];
        assert_eq!(all.map(code), [0, 1, 2, 3]);
    }

    #[test]
    fn the_strongest_verdict_decides_and_nothing_is_not_a_pass() {
        use Verdict::*;
        assert_eq!(Verdict::of_all([].into_iter()), NoVerdict);
        assert_eq!(Verdict::of_all([Pass, Pass].into_iter()), Pass);
        assert_eq!(Verdict::of_all([Pass, NoVerdict].into_iter()), NoVerdict);
        assert_eq!(Verdict::of_all([NoVerdict, Fail, Pass].into_iter()), Fail);
        assert_eq!(Verdict::of_all([Fail, Broken].into_iter()), Broken);
    }
}
