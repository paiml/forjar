use super::*;

/// The most legs `matrix_runners` will count. A bigger matrix is refused, never sampled.
pub(crate) const MAX_LEGS: usize = 4096;

/// The runner values of a `${{ matrix.runner }}` job, for every leg.
///
/// The full cartesian product of the dimensions is counted (every dimension non-empty, at most
/// `MAX_LEGS`). A leg's runner is one item of the runner dimension, so checking each runner item
/// checks each leg. Every include entry must carry its own runner and is checked as a leg.
/// Refused: a matrix that is not a mapping, `exclude`, an empty, tagged or expression dimension,
/// two runner dimensions, dimensions with no runner dimension, an empty include, and an include
/// entry without a runner (it may or may not merge into a combination the model cannot see).
pub(crate) fn matrix_runners(job: &Node) -> Result<Vec<Vec<String>>, String> {
    let matrix = job
        .get("strategy")
        .and_then(|s| s.get("matrix"))
        .ok_or("has no strategy.matrix")?;
    let Node::Map {
        entries,
        props: false,
    } = matrix
    else {
        return Err("is not a mapping, so its legs cannot be checked (refused)".into());
    };
    let mut dims = MatrixDims {
        count: 0,
        legs: 1,
        runner: None,
    };
    let mut include: Option<&Node> = None;
    for e in entries {
        if e.key == "exclude" {
            return Err("uses exclude (refused)".into());
        }
        if e.key == "include" {
            include = Some(&e.value);
            continue;
        }
        match countable(&e.value) {
            Some(items) => scan_dim(&mut dims, &e.key, items)?,
            None => {
                return Err(format!(
                    "dimension {} is empty, tagged, an expression or not a list (refused)",
                    e.key
                ))
            }
        }
    }
    if dims.count == 0 && include.is_none() {
        return Err("has no dimensions or include (refused)".into());
    }
    let mut out = runner_sets(&dims)?;
    if let Some(inc) = include {
        out.extend(include_sets(inc)?);
    }
    Ok(out)
}

/// What a matrix's dimensions add up to: how many, the legs they multiply to, the runner items.
#[derive(Default)]
pub(crate) struct MatrixDims<'a> {
    count: usize,
    legs: usize,
    runner: Option<&'a [Node]>,
}

/// A dimension the model can count: a non-empty list of plain items. `None` otherwise.
pub(crate) fn countable(v: &Node) -> Option<&[Node]> {
    match v {
        Node::Seq {
            items,
            props: false,
        } if !items.is_empty()
            && !items
                .iter()
                .any(|i| i.props() || i.text().is_some_and(|t| t.contains("${{"))) =>
        {
            Some(items.as_slice())
        }
        _ => None,
    }
}

/// Counts one dimension into `state`, refusing a leg count over `MAX_LEGS` and a second runner.
pub(crate) fn scan_dim<'a>(
    state: &mut MatrixDims<'a>,
    key: &str,
    items: &'a [Node],
) -> Result<(), String> {
    state.count += 1;
    state.legs = state
        .legs
        .checked_mul(items.len())
        .filter(|n| *n <= MAX_LEGS)
        .ok_or_else(|| format!("has more than {MAX_LEGS} legs (refused)"))?;
    if key.eq_ignore_ascii_case("runner") {
        if state.runner.is_some() {
            return Err("has two runner dimensions (refused)".into());
        }
        state.runner = Some(items);
    }
    Ok(())
}

/// The label set of each runner item: each leg of the runner dimension names one of them.
pub(crate) fn runner_sets(dims: &MatrixDims) -> Result<Vec<Vec<String>>, String> {
    match dims.runner {
        Some(items) => items.iter().map(runner_label_set).collect(),
        None if dims.count > 0 => {
            Err("has dimensions but no runner dimension (cannot be checked)".into())
        }
        None => Ok(Vec::new()),
    }
}

/// The label set of each `include` entry's runner. An entry without a runner is refused.
pub(crate) fn include_sets(inc: &Node) -> Result<Vec<Vec<String>>, String> {
    let Node::Seq {
        items,
        props: false,
    } = inc
    else {
        return Err("include is not a list (refused)".into());
    };
    if items.is_empty() {
        return Err("include is empty (refused)".into());
    }
    items
        .iter()
        .map(|it| -> Result<Vec<String>, String> {
            let Node::Map { props: false, .. } = it else {
                return Err("include entry is not a mapping (refused)".into());
            };
            let runner = it
                .get("runner")
                .ok_or("include entry has no runner (refused)")?;
            runner_label_set(runner)
        })
        .collect()
}
