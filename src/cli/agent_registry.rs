//! FJ-1437: OpenClaw agent recipe registry.
//!
//! Curated library of agent deployment recipes:
//! code assistant, data analyst, security auditor, customer support.
//! Versioned, signed, composable.

use std::path::Path;

/// An agent recipe entry in the registry.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AgentRecipe {
    pub name: String,
    pub description: String,
    pub category: AgentCategory,
    pub version: String,
    pub model: String,
    pub gpu_required: bool,
    pub mcp_servers: Vec<String>,
    pub health_check: Option<String>,
    pub tags: Vec<String>,
}

/// Agent recipe category.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum AgentCategory {
    CodeAssistant,
    DataAnalyst,
    SecurityAuditor,
    CustomerSupport,
    Custom,
}

impl std::fmt::Display for AgentCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentCategory::CodeAssistant => write!(f, "code-assistant"),
            AgentCategory::DataAnalyst => write!(f, "data-analyst"),
            AgentCategory::SecurityAuditor => write!(f, "security-auditor"),
            AgentCategory::CustomerSupport => write!(f, "customer-support"),
            AgentCategory::Custom => write!(f, "custom"),
        }
    }
}

/// Agent registry.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct AgentRegistry {
    pub recipes: Vec<AgentRecipe>,
}

/// Agent registry report.
#[derive(Debug, serde::Serialize)]
pub struct AgentRegistryReport {
    pub recipes: Vec<AgentRecipe>,
    pub total: usize,
    pub categories: Vec<String>,
}

/// Load agent registry from directory.
pub fn load_agent_registry(dir: &Path) -> Result<AgentRegistry, String> {
    let index = dir.join("agents.json");
    if !index.exists() {
        return Ok(AgentRegistry::default());
    }
    let data = std::fs::read_to_string(&index).map_err(|e| format!("read: {e}"))?;
    serde_json::from_str(&data).map_err(|e| format!("parse: {e}"))
}

/// Save agent registry.
#[cfg(test)]
pub fn save_agent_registry(dir: &Path, registry: &AgentRegistry) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("mkdir: {e}"))?;
    let data = serde_json::to_string_pretty(registry).map_err(|e| format!("serialize: {e}"))?;
    std::fs::write(dir.join("agents.json"), data).map_err(|e| format!("write: {e}"))
}

/// List agent recipes.
pub fn cmd_agent_registry(dir: &Path, category: Option<&str>, json: bool) -> Result<(), String> {
    let registry = load_agent_registry(dir)?;
    let filtered = filter_by_category(&registry, category);
    let categories = collect_categories(&filtered);

    let report = AgentRegistryReport {
        total: filtered.len(),
        categories,
        recipes: filtered,
    };

    if json {
        let out = serde_json::to_string_pretty(&report).map_err(|e| format!("JSON error: {e}"))?;
        println!("{out}");
    } else {
        print_agent_report(&report);
    }
    Ok(())
}

fn filter_by_category(registry: &AgentRegistry, category: Option<&str>) -> Vec<AgentRecipe> {
    match category {
        Some(cat) => registry
            .recipes
            .iter()
            .filter(|r| format!("{}", r.category) == cat)
            .cloned()
            .collect(),
        None => registry.recipes.clone(),
    }
}

fn collect_categories(recipes: &[AgentRecipe]) -> Vec<String> {
    let mut cats: Vec<String> = recipes
        .iter()
        .map(|r| format!("{}", r.category))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    cats.sort();
    cats
}

fn print_agent_report(report: &AgentRegistryReport) {
    println!("Agent Recipe Registry");
    println!("=====================");
    println!(
        "Recipes: {} | Categories: {}",
        report.total,
        report.categories.join(", ")
    );
    println!();
    for r in &report.recipes {
        let gpu = if r.gpu_required { " [GPU]" } else { "" };
        println!(
            "  {} v{} ({}){}  — {}",
            r.name, r.version, r.category, gpu, r.description
        );
    }
}

/// Search agent recipes by name or tag.
#[cfg(test)]
pub fn search_agents<'a>(registry: &'a AgentRegistry, query: &str) -> Vec<&'a AgentRecipe> {
    let q = query.to_lowercase();
    registry
        .recipes
        .iter()
        .filter(|r| {
            r.name.to_lowercase().contains(&q)
                || r.description.to_lowercase().contains(&q)
                || r.tags.iter().any(|t| t.to_lowercase().contains(&q))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe(name: &str, category: AgentCategory) -> AgentRecipe {
        AgentRecipe {
            name: name.to_string(),
            description: String::new(),
            category,
            version: "1.0.0".to_string(),
            model: String::new(),
            gpu_required: false,
            mcp_servers: Vec::new(),
            health_check: None,
            tags: Vec::new(),
        }
    }

    fn registry(recipes: Vec<AgentRecipe>) -> AgentRegistry {
        AgentRegistry { recipes }
    }

    #[test]
    fn filter_by_category_none_returns_every_recipe_in_order() {
        let reg = registry(vec![
            recipe("alpha", AgentCategory::DataAnalyst),
            recipe("beta", AgentCategory::CodeAssistant),
        ]);
        let names: Vec<String> = filter_by_category(&reg, None)
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert_eq!(names, vec!["alpha", "beta"]);
    }

    #[test]
    fn filter_by_category_some_keeps_only_matching_category_in_order() {
        let reg = registry(vec![
            recipe("first-analyst", AgentCategory::DataAnalyst),
            recipe("coder", AgentCategory::CodeAssistant),
            recipe("second-analyst", AgentCategory::DataAnalyst),
        ]);
        let names: Vec<String> = filter_by_category(&reg, Some("data-analyst"))
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert_eq!(names, vec!["first-analyst", "second-analyst"]);
    }

    #[test]
    fn filter_by_category_compares_display_form_exactly() {
        let reg = registry(vec![recipe("coder", AgentCategory::CodeAssistant)]);
        assert!(filter_by_category(&reg, Some("CodeAssistant")).is_empty());
        assert!(filter_by_category(&reg, Some("nonexistent")).is_empty());
        assert_eq!(filter_by_category(&reg, Some("code-assistant")).len(), 1);
    }

    #[test]
    fn collect_categories_sorts_and_removes_duplicates() {
        let recipes = vec![
            recipe("support", AgentCategory::CustomerSupport),
            recipe("coder-a", AgentCategory::CodeAssistant),
            recipe("coder-b", AgentCategory::CodeAssistant),
            recipe("misc", AgentCategory::Custom),
        ];
        assert_eq!(
            collect_categories(&recipes),
            vec!["code-assistant", "custom", "customer-support"]
        );
        assert!(collect_categories(&[]).is_empty());
    }
}
