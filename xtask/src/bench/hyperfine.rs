//! Reading hyperfine's `--export-json` output. hyperfine 2 keeps one record
//! per run under `measurements`; hyperfine 1 keeps a `times` array. A
//! baseline may come from either.

use serde_json::{Map, Value, json};

/// One command's runs.
#[derive(Debug, PartialEq)]
pub struct Case {
    pub name: String,
    /// Wall-clock seconds, one per run.
    pub times: Vec<f64>,
    /// Mean peak resident memory in bytes, when hyperfine measured it.
    pub peak_rss: Option<f64>,
    /// Mean instructions retired, when the platform gave hyperfine the
    /// counter (Linux and macOS with hyperfine 2).
    pub instructions: Option<f64>,
}

pub fn parse(text: &str) -> Result<Vec<Case>, String> {
    let json: Value = serde_json::from_str(text).map_err(|e| format!("hyperfine JSON: {e}"))?;
    let results = json["results"].as_array().ok_or("hyperfine JSON has no results")?;
    results.iter().map(parse_case).collect()
}

fn parse_case(result: &Value) -> Result<Case, String> {
    let name = result["name"]
        .as_str()
        .or_else(|| result["command"].as_str())
        .ok_or("a hyperfine result has no name")?
        .to_string();
    if let Some(runs) = result["measurements"].as_array() {
        let per_run = |key: &str| -> Vec<f64> {
            runs.iter().filter_map(|run| run[key]["value"].as_f64()).collect()
        };
        let times = per_run("time_wall_clock");
        if times.is_empty() {
            return Err(format!("{name}: no wall-clock times"));
        }
        return Ok(Case {
            name,
            times,
            peak_rss: mean_of(&per_run("memory_peak_resident")),
            instructions: mean_of(&per_run("instructions")),
        });
    }
    let numbers = |key: &str| -> Vec<f64> {
        result[key]
            .as_array()
            .map_or(Vec::new(), |xs| xs.iter().filter_map(Value::as_f64).collect())
    };
    let times = numbers("times");
    if times.is_empty() {
        return Err(format!("{name}: no times"));
    }
    Ok(Case { name, times, peak_rss: mean_of(&numbers("memory_usage_byte")), instructions: None })
}

/// What a baseline keeps of a results file: each case's name, and each run's
/// time, peak memory and instructions. [`parse`] reads the same cases from
/// both, and the rest (CPU counters, exit codes, units) is most of the file.
/// One line per case, so a new baseline's diff shows which cases changed.
pub fn trim(text: &str) -> Result<String, String> {
    let json: Value = serde_json::from_str(text).map_err(|e| format!("hyperfine JSON: {e}"))?;
    let results = json["results"].as_array().ok_or("hyperfine JSON has no results")?;
    let lines: Vec<String> = results.iter().map(|result| trim_case(result).to_string()).collect();
    Ok(format!("{{\"results\": [\n{}\n]}}\n", lines.join(",\n")))
}

fn trim_case(result: &Value) -> Value {
    let mut kept = Map::new();
    let name = if result["name"].is_string() { &result["name"] } else { &result["command"] };
    kept.insert("name".into(), name.clone());
    if let Some(runs) = result["measurements"].as_array() {
        let runs = runs.iter().map(|run| {
            let read = ["time_wall_clock", "memory_peak_resident", "instructions"];
            let values = read.iter().filter(|key| !run[**key]["value"].is_null());
            values.map(|key| (key.to_string(), json!({ "value": run[*key]["value"] }))).collect()
        });
        kept.insert("measurements".into(), runs.map(Value::Object).collect());
    } else {
        for key in ["times", "memory_usage_byte"] {
            if !result[key].is_null() {
                kept.insert(key.into(), result[key].clone());
            }
        }
    }
    Value::Object(kept)
}

fn mean_of(xs: &[f64]) -> Option<f64> {
    (!xs.is_empty()).then(|| super::stats::mean(xs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_hyperfine_2_measurements() {
        let text = r#"{"results": [{"command": "./x", "name": "nqueens/rust",
            "measurements": [
              {"time_wall_clock": {"value": 1.0, "unit": "second"},
               "memory_peak_resident": {"value": 100.0, "unit": "byte"},
               "instructions": {"value": 10.0}},
              {"time_wall_clock": {"value": 3.0, "unit": "second"},
               "memory_peak_resident": {"value": 300.0, "unit": "byte"},
               "instructions": {"value": 30.0}}]}]}"#;
        let cases = parse(text).unwrap();
        assert_eq!(cases[0].name, "nqueens/rust");
        assert_eq!(cases[0].times, vec![1.0, 3.0]);
        assert_eq!(cases[0].peak_rss, Some(200.0));
        assert_eq!(cases[0].instructions, Some(20.0));
    }

    #[test]
    fn a_trimmed_file_gives_the_same_cases() {
        let version_2 = r#"{"schema_version": 1, "results": [{"command": "./x", "name": "a/rust",
            "summary": {"mean": 1.0},
            "measurements": [
              {"time_wall_clock": {"value": 0.106299694, "unit": "second"},
               "time_cpu": {"value": 0.14, "unit": "second"},
               "memory_peak_resident": {"value": 18964480.0, "unit": "byte"},
               "instructions": {"value": 394117171}, "exit_code": 0},
              {"time_wall_clock": {"value": 0.2, "unit": "second"}, "exit_code": 0}]}]}"#;
        let version_1 = r#"{"results": [{"command": "a/flux", "mean": 2.0, "stddev": 0.1,
            "times": [1.5, 2.5], "memory_usage_byte": [10, 30]}]}"#;
        for text in [version_2, version_1] {
            let trimmed = trim(text).unwrap();
            assert_eq!(parse(&trimmed).unwrap(), parse(text).unwrap());
            for dropped in ["exit_code", "time_cpu", "summary", "unit", "mean", "schema_version"] {
                assert!(!trimmed.contains(dropped), "{dropped} is kept: {trimmed}");
            }
            assert_eq!(trim(&trimmed).unwrap(), trimmed);
        }
    }

    #[test]
    fn reads_hyperfine_1_times() {
        let text = r#"{"results": [{"command": "qsort/flux", "mean": 2.0,
            "times": [1.5, 2.5], "memory_usage_byte": [10, 30]}]}"#;
        let cases = parse(text).unwrap();
        assert_eq!(cases[0].name, "qsort/flux");
        assert_eq!(cases[0].times, vec![1.5, 2.5]);
        assert_eq!(cases[0].peak_rss, Some(20.0));
        assert_eq!(cases[0].instructions, None);
    }
}
