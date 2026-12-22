use std::path::Path;

#[cfg(test)]
mod tests;

/// Outcome of one signal read; serialized as the `status` field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Ok,
    NotMeasured,
    NotApplicable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub signal: &'static str,
    pub unit: &'static str,
    pub value_num: Option<f64>,
    pub value_text: Option<String>,
    pub status: Status,
    pub reason: String,
}

/// Why a signal has no value: its status and the reason.
type Miss = (Status, String);

enum Value {
    Num(f64),
    Text(String),
}

/// Read every signal once. `proc` is the /proc root (production: `/proc`).
pub fn collect(proc: &Path, linux: bool) -> Vec<Sample> {
    let row = |signal, unit, got: Result<f64, Miss>| sample(signal, unit, got.map(Value::Num));
    let la = read(proc, "loadavg", linux);
    let mi = read(proc, "meminfo", linux);
    let up = read(proc, "uptime", linux);
    let boot = read(proc, "sys/kernel/random/boot_id", linux);
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get() as f64)
        .map_err(|e| (Status::NotMeasured, format!("available_parallelism: {e}")));
    let mem = |key| on(&mi, |t| kb(t, key));
    vec![
        row("host.load1", "load", on(&la, |t| word(t, 0, "load1"))),
        row("host.load5", "load", on(&la, |t| word(t, 1, "load5"))),
        row("host.tasks", "count", on(&la, tasks)),
        row("host.mem_avail", "bytes", mem("MemAvailable:")),
        row("host.mem_total", "bytes", mem("MemTotal:")),
        row("host.swap_used", "bytes", on(&mi, swap_used)),
        row("host.uptime", "seconds", on(&up, |t| word(t, 0, "uptime"))),
        sample("host.boot_id", "", boot.and_then(|t| boot_id(&t))),
        row("host.cpus", "count", cpus),
    ]
}

fn read(proc: &Path, rel: &str, linux: bool) -> Result<String, Miss> {
    if !linux {
        return Err((Status::NotApplicable, String::new()));
    }
    std::fs::read_to_string(proc.join(rel))
        .map_err(|e| (Status::NotMeasured, format!("{rel}: {e}")))
}

/// Apply `f` to a file's text, or pass its read failure on.
fn on(t: &Result<String, Miss>, f: impl FnOnce(&str) -> Result<f64, Miss>) -> Result<f64, Miss> {
    t.as_ref().map_err(Clone::clone).and_then(|x| f(x.as_str()))
}

fn word(text: &str, i: usize, what: &str) -> Result<f64, Miss> {
    num(text.split_whitespace().nth(i), what)
}

/// Field 4 of /proc/loadavg is `running/total`; the signal is the total.
fn tasks(text: &str) -> Result<f64, Miss> {
    let run = text.split_whitespace().nth(3).unwrap_or("");
    num(run.split_once('/').map(|(_, n)| n), "tasks")
}

/// `key` is a `/proc/meminfo` line such as `MemTotal:`; its value is kB.
fn kb(text: &str, key: &str) -> Result<f64, Miss> {
    let line = text.lines().find(|l| l.starts_with(key));
    let line = line.ok_or_else(|| (Status::NotMeasured, format!("{key} is missing")))?;
    let bytes = word(line, 1, key)? * 1024.0;
    if !bytes.is_finite() {
        return Err((Status::NotMeasured, format!("{key} is too large")));
    }
    Ok(bytes)
}

fn swap_used(text: &str) -> Result<f64, Miss> {
    let (total, free) = (kb(text, "SwapTotal:")?, kb(text, "SwapFree:")?);
    if free > total {
        return Err((
            Status::NotMeasured,
            "SwapFree is larger than SwapTotal".into(),
        ));
    }
    Ok(total - free)
}

fn boot_id(text: &str) -> Result<Value, Miss> {
    let id = text.trim();
    if id.is_empty() {
        return Err((Status::NotMeasured, "boot_id is empty".into()));
    }
    Ok(Value::Text(id.to_string()))
}

/// A finite, non-negative number, or the reason it is not one.
fn num(field: Option<&str>, what: &str) -> Result<f64, Miss> {
    let s = field.ok_or_else(|| (Status::NotMeasured, format!("{what} is missing")))?;
    match s.parse::<f64>() {
        Ok(v) if v.is_finite() && v >= 0.0 => Ok(v),
        _ => Err((
            Status::NotMeasured,
            format!("{what} is not a finite number: {s:?}"),
        )),
    }
}

fn sample(signal: &'static str, unit: &'static str, got: Result<Value, Miss>) -> Sample {
    let (status, value_num, value_text, reason) = match got {
        Ok(Value::Num(n)) => (Status::Ok, Some(n), None, String::new()),
        Ok(Value::Text(t)) => (Status::Ok, None, Some(t), String::new()),
        Err((status, reason)) => (status, None, None, reason),
    };
    Sample {
        signal,
        unit,
        value_num,
        value_text,
        status,
        reason,
    }
}
