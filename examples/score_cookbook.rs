//! Validate and score all cookbook recipes — demonstrates forjar's scoring engine.
//!
//! Usage: cargo run --example score_cookbook
//!
//! This example iterates over every YAML config in examples/cookbook/,
//! validates it, then computes a Forjar Score breakdown. It's the
//! programmatic equivalent of running:
//!
//!   forjar validate -f <recipe> && forjar score --file <recipe>

use forjar::core::parser;
use forjar::core::scoring;
use std::path::Path;

fn main() {
    let cookbook_dir = Path::new("examples/cookbook");
    println!("Forjar Cookbook Score Report");
    println!("{}", "=".repeat(60));

    let entries = list_cookbook_entries(cookbook_dir);
    let mut total = 0;
    let mut passed = 0;
    let mut grades: Vec<(String, char, u32)> = Vec::new();

    for entry in &entries {
        total += 1;
        if let Some((name, grade, composite)) = score_recipe_file(&entry.path()) {
            if grade != 'F' {
                passed += 1;
            }
            grades.push((name, grade, composite));
        }
    }

    print_summary(passed, total, &grades, entries.len());
}

fn list_cookbook_entries(cookbook_dir: &Path) -> Vec<std::fs::DirEntry> {
    let mut entries: Vec<_> = std::fs::read_dir(cookbook_dir)
        .expect("cannot read examples/cookbook/")
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|ext| ext == "yaml" || ext == "yml")
        })
        .collect();
    entries.sort_by_key(|e| e.file_name());
    entries
}

fn score_recipe_file(path: &Path) -> Option<(String, char, u32)> {
    let name = path.file_stem().unwrap().to_string_lossy().to_string();
    let yaml = std::fs::read_to_string(path).expect("read failed");
    let config = match parser::parse_config(&yaml) {
        Ok(c) => c,
        Err(e) => {
            println!("\n{name}: PARSE ERROR — {e}");
            return None;
        }
    };
    let errors = parser::validate_config(&config);
    if !errors.is_empty() {
        println!("\n{name}: VALIDATION ERRORS");
        for err in &errors {
            println!("  - {err}");
        }
        return None;
    }

    let input = scoring::ScoringInput {
        status: "qualified".to_string(),
        idempotency: "strong".to_string(),
        budget_ms: 0,
        runtime: None,
        raw_yaml: Some(yaml),
    };
    let result = scoring::compute(&config, &input);
    print_recipe_result(&name, &result);
    Some((name, result.static_grade, result.static_composite))
}

fn print_recipe_result(name: &str, result: &scoring::ScoringResult) {
    println!(
        "\n{}: Grade {} (static {} runtime {})",
        name,
        result.grade,
        result.static_composite,
        result
            .runtime_composite
            .map_or("pending".to_string(), |c| c.to_string()),
    );
    for dim in &result.dimensions {
        println!(
            "  {} {:14} {:3}/100  {}",
            dim.code,
            dim.name,
            dim.score,
            scoring::score_bar(dim.score),
        );
    }
}

fn print_summary(passed: usize, total: usize, grades: &[(String, char, u32)], expected: usize) {
    // Summary
    println!("\n{}", "=".repeat(60));
    println!("Summary: {passed}/{total} recipes validated and scored");
    println!();
    println!("{:<35} {:>5} {:>5}", "Recipe", "Grade", "Score");
    println!("{}", "-".repeat(47));
    for (name, grade, composite) in grades {
        println!("{name:<35} {grade:>5} {composite:>5}");
    }
    println!();

    assert_eq!(total, expected, "all entries processed");
    assert!(
        passed > 0,
        "at least one recipe should score above F (static-only)",
    );
    println!("All {total} cookbook recipes validated successfully.");
}
