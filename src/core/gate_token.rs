//! `gate prove` token claim check (forjar#1993): the signing token must name
//! the bundle digest, the repository, the signing workflow and the default
//! branch. Pure: no I/O, no signature check, no clock.

use crate::core::error::ForjarError;

/// Claims read from the signing token. Owned, so a claim string with a JSON
/// escape (an escaped quote, or a non-ASCII character spelt as a unicode escape)
/// parses as text instead of failing a borrow.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Claims {
    pub audience: String,
    pub repository: String,
    pub workflow: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
}

/// Values the token must carry.
#[derive(Debug, Clone)]
pub struct Expect<'a> {
    pub digest: &'a str,
    pub repository: &'a str,
    pub workflow: &'a str,
    pub default_ref: &'a str,
}

/// Compares audience, repository, workflow and ref in that order and names the
/// first mismatch. Equality is exact: no trim, no case folding.
pub fn check_claims(claims: &Claims, expect: &Expect<'_>) -> Result<(), ForjarError> {
    let mismatch = if claims.audience != expect.digest {
        "token audience is not the bundle digest"
    } else if claims.repository != expect.repository {
        "token repository is not the expected repository"
    } else if claims.workflow != expect.workflow {
        "token workflow is not the expected signing workflow"
    } else if claims.git_ref != expect.default_ref {
        "token ref is not the default branch"
    } else {
        return Ok(());
    };
    Err(ForjarError::validation(mismatch))
}

/// A bundle with no signing token is refused as `unsigned` before any claim is
/// compared; the message names the missing token. A present token goes to
/// `check_claims`.
pub fn check_signed(token: Option<&Claims>, expect: &Expect<'_>) -> Result<(), ForjarError> {
    let claims =
        token.ok_or_else(|| ForjarError::validation("unsigned: the signing token is missing"))?;
    check_claims(claims, expect)
}
