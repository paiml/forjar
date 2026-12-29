//! Import infrastructure.

use crate::core::types;
use crate::transport;
use std::path::Path;

/// #1410: keep only packages whose dpkg status is `ii` or `hi` (installed; `hi` is on hold).
/// Input lines are `<status-abbrev> <package>`; the package name is returned.
pub(crate) fn installed_package_names(out: &str) -> Vec<String> {
    out.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let status = parts.next()?;
            let name = parts.next()?;
            (status.starts_with("ii") || status.starts_with("hi")).then(|| name.to_string())
        })
        .collect()
}

fn scan_packages(
    machine: &types::Machine,
    machine_name: &str,
    verbose: bool,
    smart: bool,
) -> (String, usize) {
    let mut yaml = String::new();
    let mut count = 0;
    if verbose {
        eprintln!("Scanning installed packages on {}...", machine.addr);
    }

    // Smart mode: only manually installed packages (not auto-installed deps)
    // #1410: the status column keeps removed (`rc`) packages out of the scan.
    let script = if smart {
        "apt-mark showmanual 2>/dev/null | sort"
    } else {
        "dpkg-query -W -f='${db:Status-Abbrev} ${Package}\\n' 2>/dev/null | sort | head -100"
    };

    // Smart mode: get base system packages to exclude
    let base_packages: std::collections::HashSet<String> = if smart {
        get_base_manifest_packages(machine, verbose)
    } else {
        std::collections::HashSet::new()
    };

    match transport::exec_script(machine, script) {
        Ok(output) => {
            let names: Vec<String> = if smart {
                output.stdout.lines().map(String::from).collect()
            } else {
                installed_package_names(&output.stdout)
            };
            let packages: Vec<&str> = names
                .iter()
                .map(String::as_str)
                .filter(|l| !l.is_empty())
                .filter(|l| !smart || !base_packages.contains(*l))
                .take(if smart { 200 } else { 50 })
                .collect();
            if !packages.is_empty() {
                yaml.push_str("  imported-packages:\n");
                yaml.push_str("    type: package\n");
                yaml.push_str(&format!("    machine: {machine_name}\n"));
                yaml.push_str("    provider: apt\n");
                yaml.push_str("    packages:\n");
                for pkg in &packages {
                    yaml.push_str(&format!("      - {pkg}\n"));
                }
                yaml.push('\n');
                count += 1;
                if verbose {
                    eprintln!("  Found {} packages", packages.len());
                }
            }
        }
        Err(e) => {
            if verbose {
                eprintln!("  Package scan failed: {e}");
            }
        }
    }
    (yaml, count)
}

fn scan_services(machine: &types::Machine, machine_name: &str, verbose: bool) -> (String, usize) {
    let mut yaml = String::new();
    let mut count = 0;
    if verbose {
        eprintln!("Scanning enabled services on {}...", machine.addr);
    }
    let script =
        "systemctl list-unit-files --type=service --state=enabled --no-legend 2>/dev/null \
         | awk '{print $1}' | sed 's/\\.service$//' | sort";
    match transport::exec_script(machine, script) {
        Ok(output) => {
            let services: Vec<&str> = output
                .stdout
                .lines()
                .filter(|l| !l.is_empty() && !l.starts_with("UNIT"))
                .collect();
            for svc in &services {
                let id = format!("svc-{}", svc.replace('.', "-"));
                yaml.push_str(&format!("  {id}:\n"));
                yaml.push_str("    type: service\n");
                yaml.push_str(&format!("    machine: {machine_name}\n"));
                yaml.push_str(&format!("    name: {svc}\n"));
                yaml.push_str("    state: running\n");
                yaml.push_str("    enabled: true\n\n");
                count += 1;
            }
            if verbose {
                eprintln!("  Found {} enabled services", services.len());
            }
        }
        Err(e) => {
            if verbose {
                eprintln!("  Service scan failed: {e}");
            }
        }
    }
    (yaml, count)
}

fn scan_files(machine: &types::Machine, machine_name: &str, verbose: bool) -> (String, usize) {
    let mut yaml = String::new();
    let mut count = 0;
    if verbose {
        eprintln!("Scanning config files on {}...", machine.addr);
    }
    let script = "find /etc -maxdepth 2 -name '*.conf' -type f 2>/dev/null | sort | head -20";
    match transport::exec_script(machine, script) {
        Ok(output) => {
            let files: Vec<&str> = output.stdout.lines().filter(|l| !l.is_empty()).collect();
            let owned: Vec<String> = files.iter().map(|s| s.to_string()).collect();
            let ids = file_resource_ids(&owned);
            for (file_path, id) in files.iter().zip(ids) {
                yaml.push_str(&format!("  {id}:\n"));
                yaml.push_str("    type: file\n");
                yaml.push_str(&format!("    machine: {machine_name}\n"));
                yaml.push_str(&format!("    path: {file_path}\n"));
                yaml.push_str(&format!("    # source: configs{file_path}\n"));
                yaml.push_str("    owner: root\n");
                yaml.push_str("    group: root\n");
                yaml.push_str("    mode: \"0644\"\n\n");
                count += 1;
            }
            if verbose {
                eprintln!("  Found {} config files", files.len());
            }
        }
        Err(e) => {
            if verbose {
                eprintln!("  File scan failed: {e}");
            }
        }
    }
    (yaml, count)
}

/// One resource id per file path (#1409). The id is `file-<stem>`; a stem already
/// taken by an earlier path gets `-2`, `-3`, ... so no key is emitted twice.
pub(crate) fn file_resource_ids(paths: &[String]) -> Vec<String> {
    let mut used = std::collections::HashSet::new();
    paths
        .iter()
        .map(|p| {
            let stem = Path::new(p)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("config");
            let base = format!("file-{}", stem.replace('.', "-"));
            let mut id = base.clone();
            let mut n = 2;
            while !used.insert(id.clone()) {
                id = format!("{base}-{n}");
                n += 1;
            }
            id
        })
        .collect()
}

fn scan_users(machine: &types::Machine, machine_name: &str, verbose: bool) -> (String, usize) {
    let mut yaml = String::new();
    let mut count = 0;
    if verbose {
        eprintln!("Scanning local users on {}...", machine.addr);
    }
    let script = "awk -F: '$3 >= 1000 && $3 < 65534 {print $1\":\"$6\":\"$7}' /etc/passwd";
    match transport::exec_script(machine, script) {
        Ok(output) => {
            let users: Vec<&str> = output.stdout.lines().filter(|l| !l.is_empty()).collect();
            for user_line in &users {
                let parts: Vec<&str> = user_line.split(':').collect();
                if parts.len() >= 3 {
                    let uname = parts[0];
                    let home = parts[1];
                    let shell = parts[2];
                    let id = format!("user-{uname}");
                    yaml.push_str(&format!("  {id}:\n"));
                    yaml.push_str("    type: user\n");
                    yaml.push_str(&format!("    machine: {machine_name}\n"));
                    yaml.push_str(&format!("    name: {uname}\n"));
                    yaml.push_str(&format!("    home: {home}\n"));
                    yaml.push_str(&format!("    shell: {shell}\n\n"));
                    count += 1;
                }
            }
            if verbose {
                eprintln!("  Found {} users", users.len());
            }
        }
        Err(e) => {
            if verbose {
                eprintln!("  User scan failed: {e}");
            }
        }
    }
    (yaml, count)
}

/// The imported cron command as a quoted YAML scalar (#1408). A JSON string is a
/// valid YAML double-quoted scalar, so `: ` and ` #` in the command stay literal.
pub(crate) fn cron_command_yaml(command: &str) -> String {
    serde_json::to_string(command).unwrap_or_else(|_| format!("\"{command}\""))
}

/// Split one crontab line into (schedule, command) (#1407). The five schedule
/// fields are separated by any run of spaces or tabs; the rest of the line is the
/// command. None when the line has fewer than five fields or no command.
pub(crate) fn split_cron_line(line: &str) -> Option<(String, String)> {
    let mut rest = line.trim_start();
    let mut fields: Vec<&str> = Vec::with_capacity(5);
    for _ in 0..5 {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        if end == 0 {
            return None;
        }
        fields.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    if rest.is_empty() {
        return None;
    }
    Some((fields.join(" "), rest.to_string()))
}

fn scan_cron(machine: &types::Machine, machine_name: &str, verbose: bool) -> (String, usize) {
    let mut yaml = String::new();
    let mut count = 0;
    if verbose {
        eprintln!("Scanning cron jobs on {}...", machine.addr);
    }
    let script = "crontab -l 2>/dev/null | grep -v '^#' | grep -v '^$' || true";
    match transport::exec_script(machine, script) {
        Ok(output) => {
            let jobs: Vec<&str> = output.stdout.lines().filter(|l| !l.is_empty()).collect();
            for (i, job) in jobs.iter().enumerate() {
                if let Some((schedule, command)) = split_cron_line(job) {
                    let id = format!("cron-job-{}", i + 1);
                    yaml.push_str(&format!("  {id}:\n"));
                    yaml.push_str("    type: cron\n");
                    yaml.push_str(&format!("    machine: {machine_name}\n"));
                    yaml.push_str(&format!("    name: imported-cron-{}\n", i + 1));
                    yaml.push_str(&format!("    schedule: \"{schedule}\"\n"));
                    yaml.push_str(&format!("    command: {}\n", cron_command_yaml(&command)));
                    yaml.push_str("    owner: root\n\n");
                    count += 1;
                }
            }
            if verbose {
                eprintln!("  Found {} cron jobs", jobs.len());
            }
        }
        Err(e) => {
            if verbose {
                eprintln!("  Cron scan failed: {e}");
            }
        }
    }
    (yaml, count)
}

/// Get packages from the Ubuntu base manifest (base system packages to exclude in smart mode).
fn get_base_manifest_packages(
    machine: &types::Machine,
    verbose: bool,
) -> std::collections::HashSet<String> {
    let script =
        "cat /usr/share/ubuntu-manifest/*.manifest 2>/dev/null | awk '{print $1}' | sort -u";
    match transport::exec_script(machine, script) {
        Ok(output) => {
            let pkgs: std::collections::HashSet<String> = output
                .stdout
                .lines()
                .filter(|l| !l.is_empty())
                .map(|l| l.split(':').next().unwrap_or(l).to_string()) // strip :amd64 suffix
                .collect();
            if verbose {
                eprintln!("  Base manifest: {} packages excluded", pkgs.len());
            }
            pkgs
        }
        Err(_) => {
            if verbose {
                eprintln!("  No base manifest found, using apt-mark only");
            }
            std::collections::HashSet::new()
        }
    }
}

type ImportScanner = fn(&types::Machine, &str, bool) -> (String, usize);

fn run_import_scans(
    machine: &types::Machine,
    machine_name: &str,
    scan: &[String],
    verbose: bool,
    smart: bool,
) -> (String, usize) {
    let scan_set: std::collections::HashSet<&str> = scan.iter().map(|s| s.as_str()).collect();
    let mut resources_yaml = String::new();
    let mut resource_count = 0;

    if scan_set.contains("packages") {
        let (yaml, count) = scan_packages(machine, machine_name, verbose, smart);
        resources_yaml.push_str(&yaml);
        resource_count += count;
    }
    let scanners: [(&str, ImportScanner); 4] = [
        ("services", scan_services),
        ("files", scan_files),
        ("users", scan_users),
        ("cron", scan_cron),
    ];
    for (key, scanner) in scanners {
        if scan_set.contains(key) {
            let (yaml, count) = scanner(machine, machine_name, verbose);
            resources_yaml.push_str(&yaml);
            resource_count += count;
        }
    }
    (resources_yaml, resource_count)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn cmd_import(
    addr: &str,
    user: &str,
    name: Option<&str>,
    output: &Path,
    scan: &[String],
    verbose: bool,
    smart: bool,
) -> Result<(), String> {
    let machine_name = name.unwrap_or_else(|| {
        if addr == "localhost" || addr == "127.0.0.1" {
            "localhost"
        } else {
            addr.split('.').next().unwrap_or("imported")
        }
    });

    let machine = types::Machine::ssh(machine_name, addr, user);
    let (resources_yaml, resource_count) =
        run_import_scans(&machine, machine_name, scan, verbose, smart);

    let config_yaml = format!(
        r#"# Generated by: forjar import --addr {addr}
# Review and customize before applying.
version: "1.0"
name: imported-{machine_name}

machines:
  {machine_name}:
    hostname: {machine_name}
    addr: {addr}
    user: {user}

resources:
{resources_yaml}
policy:
  failure: stop_on_first
  tripwire: true
  lock_file: true
"#,
    );

    std::fs::write(output, &config_yaml)
        .map_err(|e| format!("cannot write {}: {}", output.display(), e))?;

    println!(
        "Imported {} resources from {} → {}",
        resource_count,
        addr,
        output.display()
    );
    Ok(())
}
