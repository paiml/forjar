//! Graph resilience analysis — parallel execution groups and execution cost estimation.

use crate::core::types;
use std::collections::{HashMap, VecDeque};
use std::path::Path;

/// Return the execution cost weight for a resource type.
///
/// Grouped by weight rather than listed per variant — the mapping is unchanged
/// and the match stays exhaustive, so a new `ResourceType` still fails to
/// compile until it is given a cost.
fn type_cost(rt: &types::ResourceType) -> u32 {
    use types::ResourceType as R;
    match rt {
        R::File | R::Cron | R::Recipe | R::WasmBundle | R::Image => 1,
        R::Mount | R::User | R::Network | R::TmpReaper => 2,
        R::CloudInstance => 3,
        R::S3Bucket => 3,
        R::SqsQueue => 3,
        R::LambdaFunction => 3,
        R::LambdaUrl => 3,
        R::Gate | R::Action => 1,
        R::AmiBake => 3,
        R::IamRole => 3,
        R::Function => 3,
        R::Queue => 3,
        R::Workflow => 3,
        R::ServiceIdentity => 3,
        R::LogSink => 3,
        R::Ec2SpotSeat => 3,
        // Archival installs a script + two units; the move itself is the timer's.
        R::Service
        | R::Pepita
        | R::Task
        | R::GithubRelease
        | R::OverlayInterface
        | R::DiskBudget
        | R::BackupSync
        | R::NasArchive => 3,
        R::Docker => 4,
        R::Package | R::Model | R::Gpu | R::Build => 5,
    }
}

/// FJ-1023: Partition the dependency graph into parallelizable execution groups
/// using topological levels (Kahn's algorithm with BFS level assignment).
///
/// Resources in the same group have no dependencies on each other and can
/// execute in parallel.
pub(crate) fn cmd_graph_resource_dependency_parallel_groups(
    file: &Path,
    json: bool,
) -> Result<(), String> {
    let content = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let config: types::ForjarConfig =
        serde_yaml_ng::from_str(&content).map_err(|e| e.to_string())?;

    if config.resources.is_empty() {
        if json {
            println!("{{\"parallel_groups\":[]}}");
        } else {
            println!("No resources to parallelize.");
        }
        return Ok(());
    }

    let groups = parallel_group_levels(&config.resources);
    print_parallel_groups(&groups, json);

    Ok(())
}

/// Assign every resource to a topological level, so that the members of a level
/// depend only on earlier levels and never on each other. Each level is sorted
/// for deterministic output.
fn parallel_group_levels(
    resources: &indexmap::IndexMap<String, types::Resource>,
) -> Vec<Vec<String>> {
    // Build in-degree map and forward adjacency (dep -> list of dependents).
    let mut in_degree: HashMap<String, usize> = HashMap::new();
    let mut forward: HashMap<String, Vec<String>> = HashMap::new();
    for (name, resource) in resources {
        in_degree.entry(name.clone()).or_insert(0);
        forward.entry(name.clone()).or_default();
        for dep in &resource.depends_on {
            forward.entry(dep.clone()).or_default().push(name.clone());
            *in_degree.entry(name.clone()).or_default() += 1;
        }
    }

    // Kahn's algorithm with level tracking.
    // Seed queue with all zero-in-degree nodes tagged at group 0.
    let mut queue: VecDeque<(String, usize)> = VecDeque::new();
    let mut roots: Vec<String> = in_degree
        .iter()
        .filter(|(_, &d)| d == 0)
        .map(|(n, _)| n.clone())
        .collect();
    roots.sort();
    for r in roots {
        queue.push_back((r, 0));
    }

    let mut groups: Vec<Vec<String>> = Vec::new();

    while let Some((node, level)) = queue.pop_front() {
        // Ensure the groups vector is large enough.
        while groups.len() <= level {
            groups.push(Vec::new());
        }
        groups[level].push(node.clone());

        let mut children: Vec<String> = forward.get(&node).cloned().unwrap_or_default();
        children.sort();
        for child in children {
            if let Some(d) = in_degree.get_mut(&child) {
                *d -= 1;
                if *d == 0 {
                    queue.push_back((child, level + 1));
                }
            }
        }
    }

    // Sort resources within each group for deterministic output.
    for group in &mut groups {
        group.sort();
    }

    groups
}

/// Render the parallel execution groups.
fn print_parallel_groups(groups: &[Vec<String>], json: bool) {
    if json {
        let items: Vec<String> = groups
            .iter()
            .enumerate()
            .map(|(i, rs)| {
                let names: Vec<String> = rs.iter().map(|r| format!("\"{r}\"")).collect();
                format!("{{\"group\":{},\"resources\":[{}]}}", i, names.join(","))
            })
            .collect();
        println!("{{\"parallel_groups\":[{}]}}", items.join(","));
    } else {
        for (i, rs) in groups.iter().enumerate() {
            println!("Group {} (parallel): {}", i, rs.join(", "));
        }
    }
}

/// Memoise `name` as a root: its own cost, and a path containing only itself.
fn memoize_root(
    name: &str,
    node_cost: u32,
    best_cost: &mut HashMap<String, u32>,
    best_path: &mut HashMap<String, Vec<String>>,
) -> (u32, Vec<String>) {
    best_cost.insert(name.to_string(), node_cost);
    best_path.insert(name.to_string(), vec![name.to_string()]);
    (node_cost, vec![name.to_string()])
}

/// The heaviest `(cost, path)` among `name`'s dependencies.
fn heaviest_dependency(
    depends_on: &[String],
    resources: &indexmap::IndexMap<String, types::Resource>,
    costs: &HashMap<String, u32>,
    best_cost: &mut HashMap<String, u32>,
    best_path: &mut HashMap<String, Vec<String>>,
    visiting: &mut std::collections::HashSet<String>,
) -> (u32, Vec<String>) {
    let mut max_dep_cost = 0u32;
    let mut max_dep_path: Vec<String> = Vec::new();
    for dep in depends_on {
        let (dc, dp) = longest_path_to(dep, resources, costs, best_cost, best_path, visiting);
        if dc > max_dep_cost {
            max_dep_cost = dc;
            max_dep_path = dp;
        }
    }
    (max_dep_cost, max_dep_path)
}

/// Longest weighted path ending at `name`, memoised in `best_cost`/`best_path`.
fn longest_path_to(
    name: &str,
    resources: &indexmap::IndexMap<String, types::Resource>,
    costs: &HashMap<String, u32>,
    best_cost: &mut HashMap<String, u32>,
    best_path: &mut HashMap<String, Vec<String>>,
    visiting: &mut std::collections::HashSet<String>,
) -> (u32, Vec<String>) {
    if let Some(&c) = best_cost.get(name) {
        return (c, best_path.get(name).cloned().unwrap_or_default());
    }
    if visiting.contains(name) {
        // Cycle protection — return just this node's cost.
        let c = costs.get(name).copied().unwrap_or(1);
        return (c, vec![name.to_string()]);
    }
    visiting.insert(name.to_string());

    let node_cost = costs.get(name).copied().unwrap_or(1);
    let res = match resources.get(name) {
        Some(r) => r,
        None => return memoize_root(name, node_cost, best_cost, best_path),
    };

    if res.depends_on.is_empty() {
        // Root node — path is just itself.
        return memoize_root(name, node_cost, best_cost, best_path);
    }

    // Find the dependency with the longest path to it.
    let (max_dep_cost, max_dep_path) = heaviest_dependency(
        &res.depends_on,
        resources,
        costs,
        best_cost,
        best_path,
        visiting,
    );

    let total = max_dep_cost + node_cost;
    let mut path = max_dep_path;
    path.push(name.to_string());
    best_cost.insert(name.to_string(), total);
    best_path.insert(name.to_string(), path.clone());
    (total, path)
}

/// Print the execution-cost summary in the requested format.
fn print_execution_cost(
    total_resources: usize,
    total_cost: u32,
    critical_path_cost: u32,
    critical_path: &[String],
    json: bool,
) {
    if json {
        let path_items: Vec<String> = critical_path.iter().map(|n| format!("\"{n}\"")).collect();
        println!(
            "{{\"execution_cost\":{{\"total_resources\":{},\"total_cost\":{},\"critical_path_cost\":{},\"critical_path\":[{}]}}}}",
            total_resources, total_cost, critical_path_cost, path_items.join(",")
        );
    } else {
        println!("Total resources: {total_resources}");
        println!("Total estimated cost: {total_cost}");
        println!(
            "Critical path cost: {} (path: {})",
            critical_path_cost,
            critical_path.join(" -> ")
        );
    }
}

/// FJ-1026: Estimate total execution cost by weighting resources by type and
/// computing the critical path (longest weighted path through the DAG).
pub(crate) fn cmd_graph_resource_dependency_execution_cost(
    file: &Path,
    json: bool,
) -> Result<(), String> {
    let content = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let config: types::ForjarConfig =
        serde_yaml_ng::from_str(&content).map_err(|e| e.to_string())?;

    if config.resources.is_empty() {
        if json {
            println!("{{\"execution_cost\":{{\"total_resources\":0,\"total_cost\":0,\"critical_path_cost\":0,\"critical_path\":[]}}}}");
        } else {
            println!("No resources to analyze.");
        }
        return Ok(());
    }

    let total_resources = config.resources.len();

    // Compute individual costs and total cost.
    let costs: HashMap<String, u32> = config
        .resources
        .iter()
        .map(|(name, res)| (name.clone(), type_cost(&res.resource_type)))
        .collect();

    let total_cost: u32 = costs.values().sum();

    // Find the critical path (longest weighted path) using DFS with memoization.
    // For each node, compute the maximum cost path starting from that node
    // (following reverse dependency direction: node -> its dependents).
    // Actually, the critical path is the longest path from any root to any leaf,
    // weighted by node costs. We compute it by finding the longest path ending
    // at each node (sum of costs along the path from a root to that node).
    let mut best_cost: HashMap<String, u32> = HashMap::new();
    let mut best_path: HashMap<String, Vec<String>> = HashMap::new();

    let names: Vec<String> = config.resources.keys().cloned().collect();
    for name in &names {
        let mut visiting = std::collections::HashSet::new();
        longest_path_to(
            name,
            &config.resources,
            &costs,
            &mut best_cost,
            &mut best_path,
            &mut visiting,
        );
    }

    // Find the node with the highest accumulated cost — that's the critical path endpoint.
    let (critical_path_cost, critical_path) = names
        .iter()
        .map(|n| {
            let c = best_cost.get(n).copied().unwrap_or(0);
            let p = best_path.get(n).cloned().unwrap_or_default();
            (c, p)
        })
        .max_by_key(|(c, _)| *c)
        .unwrap_or((0, Vec::new()));

    print_execution_cost(
        total_resources,
        total_cost,
        critical_path_cost,
        &critical_path,
        json,
    );

    Ok(())
}
