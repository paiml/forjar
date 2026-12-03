//! W05a: parse-time validation of an `iam_role`. A templated value (`{{ .. }}`) gets a
//! valid stand-in; every literal value is still checked.

use super::*;

fn fill(v: &str, stand: &str) -> String {
    let templated = v
        .split_once("{{")
        .is_some_and(|(_, rest)| rest.contains("}}"));
    if templated {
        stand.into()
    } else {
        v.into()
    }
}

fn fill_opt(v: &mut Option<String>, stand: &str) {
    *v = v.as_deref().map(|x| fill(x, stand));
}

fn fill_vec(v: &mut [String], stand: &str) {
    v.iter_mut().for_each(|x| *x = fill(x, stand));
}

pub(super) fn validate_iam_role(id: &str, resource: &Resource, errors: &mut Vec<ValidationError>) {
    let mut r = resource.clone();
    let s = &mut r.iam;
    fill_opt(&mut s.role, "x-role");
    fill_opt(&mut s.path, "/");
    fill_opt(&mut s.description, "x");
    fill_vec(&mut s.trust, "x.amazonaws.com");
    fill_vec(&mut s.managed_policy_arns, "arn:aws:iam::aws:policy/x");
    for p in &mut s.inline_policies {
        p.name = fill(&p.name, "x");
        for st in &mut p.statements {
            st.effect = fill(&st.effect, "Allow");
            fill_vec(&mut st.actions, "x:Y");
            fill_vec(&mut st.resources, "arn:aws:s3:::x");
        }
    }
    s.tags = s
        .tags
        .iter()
        .map(|(k, v)| (fill(k, "x"), fill(v, "x")))
        .collect();
    if let Err(e) = crate::resources::iam_role::spec_of(&r) {
        errors.push(ValidationError {
            message: format!("resource '{id}' (iam_role): {e}"),
        });
    }
}
