//! Frozen pre-flight contract for generated simulations.
//!
//! The model implements only `run(config)` (plus optional `plot`). HAOPaper owns the
//! entrypoint file: it reads `--config`, seeds nothing itself, creates the output
//! directories, writes `result.json` with **every** frozen metric (a missing key is an
//! explicit error naming the metric, never a `KeyError` inside model code) and a CSV.
use haopaper_domain::{CodeFile, SimulationCode};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

/// Fixed entrypoint names owned by the harness, per language.
pub const PYTHON_ENTRYPOINT: &str = "main.py";
pub const MATLAB_ENTRYPOINT: &str = "haopaper_main.m";
/// Fixed model module the generated code must provide.
pub const PYTHON_MODEL: &str = "haopaper_model.py";
pub const MATLAB_MODEL: &str = "haopaper_model.m";

pub fn harness_entrypoint(language: &str) -> &'static str {
    if language == "matlab" { MATLAB_ENTRYPOINT } else { PYTHON_ENTRYPOINT }
}

pub fn model_module(language: &str) -> &'static str {
    if language == "matlab" { MATLAB_MODEL } else { PYTHON_MODEL }
}

/// The harness shipped as the job's Python entrypoint.
pub const PYTHON_HARNESS: &str = r#"# HAOPaper simulation harness. Generated code only implements haopaper_model.run(config).
import argparse, json, math, random, sys
from pathlib import Path


def _clean(value):
    if isinstance(value, dict):
        return {str(k): _clean(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [_clean(v) for v in value]
    if isinstance(value, bool):
        return value
    if isinstance(value, float) and not math.isfinite(value):
        return None
    return value


def _number(value):
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    return value if math.isfinite(float(value)) else None


def seed(config):
    """Seed stdlib/numpy/torch from config['seed']; absent libraries are skipped."""
    value = int(config.get('seed') or 0)
    random.seed(value)
    try:
        import numpy as np
        np.random.seed(value % (2 ** 32 - 1))
    except Exception:
        pass
    try:
        import torch
        torch.manual_seed(value)
        if torch.cuda.is_available():
            torch.cuda.manual_seed_all(value)
    except Exception:
        pass
    return value


def device(config, prefer=None):
    """Map config['device'] (a CUDA_VISIBLE_DEVICES value) to a torch device string."""
    want = prefer if prefer in ('cpu', 'cuda') else ('cuda' if str(config.get('device') or '').strip() else 'cpu')
    try:
        import torch
        if want == 'cuda' and not torch.cuda.is_available():
            want = 'cpu'
    except Exception:
        pass
    return want


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--config', required=True)
    args = parser.parse_args()
    config = json.loads(Path(args.config).read_text(encoding='utf-8'))
    out = Path(config['output_directory'])
    out.mkdir(parents=True, exist_ok=True)
    (out / 'figures').mkdir(parents=True, exist_ok=True)
    seed(config)
    import haopaper_model as model
    values = model.run(config)
    if not isinstance(values, dict):
        raise TypeError('run(config) must return a dict of frozen metric name -> value')
    notes = [str(n) for n in values.get('_notes', [])] if isinstance(values.get('_notes'), list) else []
    files = [str(f) for f in values.get('_files', [])] if isinstance(values.get('_files'), list) else []
    default_method = config.get('baseline') or 'primary'
    metrics = {}
    missing = []
    for definition in config['metrics']:
        name = definition['name']
        if name not in values:
            missing.append(name)
            continue
        metric = values[name] if isinstance(values[name], dict) else {'value': values[name]}
        value = _number(metric.get('value'))
        if value is None and metric.get('value') is not None:
            notes.append('metric ' + name + ' is not a finite number; null recorded')
        conditions = metric.get('conditions')
        if not isinstance(conditions, dict) or not conditions:
            conditions = {'split': config.get('experiment_id') or 'main'}
        sample_count = metric.get('sample_count')
        if isinstance(sample_count, bool) or not isinstance(sample_count, int) or sample_count < 1:
            sample_count = 1
        metrics[name] = {
            'name': name,
            'unit': metric.get('unit') or definition['unit'],
            'value': value,
            'standard_error': _number(metric.get('standard_error')),
            'sample_count': sample_count,
            'method': metric.get('method') or default_method,
            'conditions': conditions,
        }
    if missing:
        raise SystemExit('HAOPAPER_MISSING_METRIC: ' + ', '.join(missing))
    plot = getattr(model, 'plot', None)
    if callable(plot):
        extra = plot(config, metrics)
        if isinstance(extra, (list, tuple)):
            files.extend(str(f).replace('\\', '/') for f in extra)
    result = {
        'schema_version': config['schema_version'],
        'run_id': config['run_id'],
        'attempt_id': config['attempt_id'],
        'shard_id': config['shard_id'],
        'seed': config['seed'],
        'parameters': config['parameters'],
        'metrics': [metrics[d['name']] for d in config['metrics']],
        'files': sorted(set([f.replace('\\', '/') for f in files] + ['result.csv'] + [
            d + '/' + p.name for d in ('figures', 'plots') if (out / d).is_dir() for p in (out / d).iterdir() if p.is_file()
        ])),
        'notes': notes,
    }
    (out / 'result.json').write_text(
        json.dumps(_clean(result), ensure_ascii=False, allow_nan=False), encoding='utf-8'
    )
    with (out / 'result.csv').open('w', encoding='utf-8', newline='') as handle:
        handle.write('metric,value,unit,sample_count,method\n')
        for metric in result['metrics']:
            handle.write('%s,%s,%s,%s,%s\n' % (
                metric['name'], metric['value'], metric['unit'],
                metric['sample_count'], metric['method'],
            ))


if __name__ == '__main__':
    main()
"#;

/// The harness shipped as the job's MATLAB entrypoint (a script, because the runner
/// executes `run('<entrypoint>')`).
pub const MATLAB_HARNESS: &str = r"% HAOPaper simulation harness. Generated code only implements haopaper_model(config).
config = jsondecode(fileread(getenv('HAOPAPER_CONFIG')));
out = char(string(config.output_directory));
if ~exist(out, 'dir'), mkdir(out); end
if ~exist(fullfile(out, 'figures'), 'dir'), mkdir(fullfile(out, 'figures')); end
names = {config.metrics.name};
defaultMethod = 'primary';
if isfield(config, 'baseline') && ~isempty(config.baseline), defaultMethod = char(string(config.baseline)); end
values = haopaper_model(config);
notes = {};
files = {'result.csv'};
if isfield(values, '_notes'), notes = cellstr(values._notes); end
if isfield(values, '_files'), files = [files, cellstr(values._files)]; end
metrics = struct('name', {}, 'unit', {}, 'value', {}, 'standard_error', {}, ...
    'sample_count', {}, 'method', {}, 'conditions', {});
for k = 1:numel(names)
    name = names{k};
    if ~isfield(values, name)
        error('HAOPAPER_MISSING_METRIC: %s', name);
    end
    metric = values.(name);
    if ~isstruct(metric), metric = struct('value', metric); end
    value = [];
    if isfield(metric, 'value') && isnumeric(metric.value) && isscalar(metric.value) && isfinite(metric.value)
        value = double(metric.value);
    elseif ~isfield(metric, 'value') || ~isempty(metric.value)
        notes{end+1} = ['metric ' name ' is not a finite number; [] recorded'];
    end
    unit = config.metrics(k).unit;
    if isfield(metric, 'unit') && ~isempty(metric.unit), unit = char(string(metric.unit)); end
    count = 1;
    if isfield(metric, 'sample_count') && isnumeric(metric.sample_count) && isscalar(metric.sample_count) && metric.sample_count >= 1
        count = round(double(metric.sample_count));
    end
    method = defaultMethod;
    if isfield(metric, 'method') && ~isempty(metric.method), method = char(string(metric.method)); end
    conditions = struct('split', char(string(config.experiment_id)));
    if isfield(metric, 'conditions') && isstruct(metric.conditions) && ~isempty(fieldnames(metric.conditions))
        conditions = metric.conditions;
    end
    standardError = [];
    if isfield(metric, 'standard_error') && isnumeric(metric.standard_error) && isscalar(metric.standard_error) && isfinite(metric.standard_error)
        standardError = double(metric.standard_error);
    end
    metrics(end+1) = struct('name', name, 'unit', unit, 'value', {value}, ...
        'standard_error', {standardError}, 'sample_count', count, 'method', method, 'conditions', {conditions});
end
entries = dir(fullfile(out, 'figures'));
for k = 1:numel(entries)
    if ~entries(k).isdir, files{end+1} = ['figures/' entries(k).name]; end
end
result = struct('schema_version', config.schema_version, 'run_id', config.run_id, ...
    'attempt_id', config.attempt_id, 'shard_id', config.shard_id, 'seed', config.seed, ...
    'parameters', config.parameters, 'metrics', {metrics}, 'files', {files}, 'notes', {notes});
fid = fopen(fullfile(out, 'result.json'), 'w');
fwrite(fid, jsonencode(result), 'char');
fclose(fid);
csv = fopen(fullfile(out, 'result.csv'), 'w');
fprintf(csv, 'metric,value,unit,sample_count,method\n');
for k = 1:numel(metrics)
    fprintf(csv, '%s,%s,%s,%d,%s\n', metrics(k).name, mat2str(metrics(k).value), metrics(k).unit, metrics(k).sample_count, metrics(k).method);
end
fclose(csv);
";

/// HAOPaper owns the harness file: it replaces whatever the model put at the fixed
/// entrypoint, so the read-config / write-result contract cannot drift per run.
pub fn frozen_harness(language: &str) -> &'static str {
    if language == "matlab" { MATLAB_HARNESS } else { PYTHON_HARNESS }
}

/// Force the code package onto the frozen harness layout: the fixed entrypoint always
/// carries HAOPaper's harness, replacing whatever runner the model wrote. The model
/// only owns the module file (`haopaper_model.py` / `haopaper_model.m`).
pub fn apply_harness(code: &mut SimulationCode) {
    let entry = harness_entrypoint(&code.language);
    let harness = frozen_harness(&code.language).to_owned();
    code.files.retain(|file| file.path != entry);
    code.files.push(CodeFile { path: entry.to_owned(), content: harness });
    code.entrypoint = entry.to_owned();
}

/// Validate the fixed contract before any bytes are uploaded or executed.
pub fn validate_model_contract(
    language: &str,
    paths: &BTreeSet<String>,
    entrypoint: &str,
    test_entrypoint: &str,
) -> Result<(), String> {
    if !["python", "matlab"].contains(&language) {
        return Err(format!("不支持的仿真语言 {language}"));
    }
    if !paths.contains(model_module(language)) {
        return Err(format!("缺少模型模块 {}", model_module(language)));
    }
    let expected_test = if language == "python" { "test_model.py" } else { "test_model.m" };
    if entrypoint != harness_entrypoint(language) {
        return Err(format!(
            "{language} 入口必须由 harness 固定为 {}",
            harness_entrypoint(language)
        ));
    }
    if test_entrypoint != expected_test {
        return Err(format!("{language} 测试入口必须固定为 {expected_test}"));
    }
    Ok(())
}

/// Minimal config for the local dry run: tiny parameters, one seed, smoke scale.
pub fn dry_run_config(base: &Value, parameters: &Value, seed: u64, output_directory: &str) -> Value {
    let mut config = base.clone();
    config["seed"] = json!(seed);
    config["parameters"] = parameters.clone();
    config["output_directory"] = json!(output_directory);
    config["smoke"] = json!(true);
    config["experiment_id"] = json!("dry_run");
    config
}

/// Smallest numeric grid point from the frozen design, bounded for a 15 s pre-flight.
pub fn dry_parameters(parameters: &Value) -> Value {
    let mut parameters = parameters.clone();
    if let Some(object) = parameters.as_object_mut() {
        for (key, value) in object.iter_mut() {
            if let Some(number) = value.as_u64() {
                if key.contains("repeat") || key.contains("seed_count") || key.contains("trial") {
                    *value = json!(1);
                } else if number > 4 {
                    *value = json!(2);
                }
            }
        }
    }
    parameters
}

/// Locating rule mirrors the desk tools: `uv python find` first, then PATH.
/// Returns `None` when neither exists so the caller can skip the dry run.
pub fn find_local_python() -> Option<PathBuf> {
    if let Ok(output) = Command::new("uv").args(["python", "find"]).output() {
        if output.status.success() {
            let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if !path.is_empty() && Path::new(&path).is_file() {
                return Some(PathBuf::from(path));
            }
        }
    }
    for name in ["python", "python3"] {
        if let Ok(output) = Command::new(name).arg("--version").output() {
            if output.status.success() && String::from_utf8_lossy(&output.stdout).contains("Python") {
                return Some(PathBuf::from(name));
            }
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DryRun {
    /// Passed: safe to reserve remote shards.
    Passed,
    /// The tiny run exceeded its time box.
    TimedOut,
    /// The local interpreter lacks a declared dependency. The code may still be
    /// correct; the server environment is the authority, so this is not a defect.
    MissingDependency(String),
    /// The code itself failed; stderr belongs in code repair.
    Failed(String),
}

/// A missing third-party module is an environment gap, not a code defect: the
/// server venv is where dependencies are installed.
fn classify(stderr: &str, exit: Option<i32>) -> DryRun {
    if stderr.contains("ModuleNotFoundError") || stderr.contains("ImportError") {
        return DryRun::MissingDependency(stderr.trim().to_owned());
    }
    DryRun::Failed(format!("退出码 {exit:?}：{}", stderr.trim()))
}

/// What the pipeline does with a dry-run report. A code defect goes back to repair
/// before any remote shard is reserved; only a genuine environment gap proceeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DryRunAction {
    /// Go ahead and dispatch remote shards.
    Proceed,
    /// Send the stderr to code repair; the remote shard budget is untouched.
    Repair,
}

/// Verify dry-run `result.json` satisfies frozen metric units and finite numeric values
/// so unit mismatches fail locally before reserving any remote shard.
fn validate_dry_result(config: &Value, bytes: &[u8]) -> Result<(), String> {
    let result: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("预跑 result.json 解析失败：{e}"))?;
    let expected = config["metrics"]
        .as_array()
        .ok_or_else(|| "预跑配置缺少 metrics".to_owned())?;
    let actual = result["metrics"]
        .as_array()
        .ok_or_else(|| "预跑 result.json 缺少 metrics".to_owned())?;
    for def in expected {
        let Some(name) = def["name"].as_str() else { continue };
        let Some(unit) = def["unit"].as_str() else { continue };
        let Some(got) = actual.iter().find(|m| m["name"].as_str() == Some(name)) else {
            return Err(format!("HAOPAPER_MISSING_METRIC: {name}"));
        };
        if got["unit"].as_str() != Some(unit) {
            return Err(format!(
                "指标 {name} 单位必须为 {:?}，实际为 {:?}",
                unit,
                got["unit"].as_str().unwrap_or("")
            ));
        }
        if !got["value"].is_null() && got["value"].as_f64().is_none_or(|x| !x.is_finite()) {
            return Err(format!("指标 {name} 的 value 不是有限数值"));
        }
    }
    Ok(())
}

pub fn dry_run_action(report: &DryRun) -> DryRunAction {
    match report {
        DryRun::Passed | DryRun::MissingDependency(_) => DryRunAction::Proceed,
        DryRun::TimedOut | DryRun::Failed(_) => DryRunAction::Repair,
    }
}

/// Run the harness + model on one tiny config, fully time-boxed. Heavy compute still
/// belongs to the server; this only proves the generated code imports and reports metrics.
pub fn run_local_dry(
    python: &Path,
    code_directory: &Path,
    config: &Value,
    timeout: Duration,
) -> DryRun {
    let config_path = code_directory.join("dry_run_config.json");
    if std::fs::write(&config_path, serde_json::to_vec_pretty(config).unwrap_or_default()).is_err() {
        return DryRun::Failed("无法写入本地预跑配置".into());
    }
    let child = Command::new(python)
        .arg(PYTHON_ENTRYPOINT)
        .arg("--config")
        .arg(&config_path)
        .current_dir(code_directory)
        .env("HAOPAPER_CONFIG", &config_path)
        .env("CUDA_VISIBLE_DEVICES", "")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn();
    let Ok(mut child) = child else {
        return DryRun::Failed("本地 Python 无法启动".into());
    };
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = child.wait_with_output();
                let stderr = output
                    .as_ref()
                    .map(|o| String::from_utf8_lossy(&o.stderr).to_string())
                    .unwrap_or_default();
                return if status.success() {
                    if let Some(output_dir) = config["output_directory"].as_str() {
                        let result_path = Path::new(output_dir).join("result.json");
                        if let Ok(bytes) = std::fs::read(&result_path) {
                            if let Err(err) = validate_dry_result(config, &bytes) {
                                return DryRun::Failed(err);
                            }
                        }
                    }
                    DryRun::Passed
                } else {
                    let tail: String = stderr.chars().rev().take(1600).collect::<Vec<_>>().into_iter().rev().collect();
                    classify(&tail, status.code())
                };
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    return DryRun::TimedOut;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return DryRun::Failed(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|p| (*p).to_owned()).collect()
    }

    #[test]
    fn harness_contract_accepts_only_fixed_names() {
        let good = paths(&["test_model.py", PYTHON_MODEL, "receiver.py"]);
        assert!(validate_model_contract("python", &good, PYTHON_ENTRYPOINT, "test_model.py").is_ok());
        // The model may still ship its own runner; the harness name is the contract.
        assert!(validate_model_contract("python", &good, "solve.py", "test_model.py").is_err());
        assert!(validate_model_contract("python", &good, PYTHON_ENTRYPOINT, "test.py").is_err());
        assert!(
            validate_model_contract("python", &paths(&["test_model.py"]), PYTHON_ENTRYPOINT, "test_model.py").is_err(),
            "缺少模型模块必须报错"
        );
        let matlab = paths(&["test_model.m", MATLAB_MODEL]);
        assert!(validate_model_contract("matlab", &matlab, MATLAB_ENTRYPOINT, "test_model.m").is_ok());
    }

    #[test]
    fn dry_run_config_shrinks_parameters_and_keeps_the_rest() {
        let base = json!({"seed": 42, "parameters": {"n": 100}, "metrics": [{"name": "ser"}], "purpose": "validation"});
        let dry = dry_run_config(&base, &json!({"n": 2, "snr_db": 0}), 7, "C:/tmp/dry");
        assert_eq!(dry["seed"], 7);
        assert_eq!(dry["parameters"], json!({"n": 2, "snr_db": 0}));
        assert_eq!(dry["output_directory"], "C:/tmp/dry");
        assert_eq!(dry["smoke"], true);
        assert_eq!(dry["metrics"].as_array().unwrap().len(), 1);
        // The frozen design config is never mutated by the dry run.
        assert_eq!(base["seed"], 42);
    }

    #[test]
    fn dry_parameters_stay_tiny() {
        let full = json!({"m": 128, "repeats": 200, "snr_db": 2, "channel": "awgn", "use_gpu": true});
        assert_eq!(
            dry_parameters(&full),
            json!({"m": 2, "repeats": 1, "snr_db": 2, "channel": "awgn", "use_gpu": true})
        );
    }

    #[test]
    fn a_dry_run_defect_routes_to_repair_not_the_remote_queue() {
        assert_eq!(dry_run_action(&DryRun::Passed), DryRunAction::Proceed);
        // A missing local package is an environment gap, so it must not spend budget.
        assert_eq!(
            dry_run_action(&DryRun::MissingDependency("No module named 'numpy'".into())),
            DryRunAction::Proceed
        );
        // Real code defects go back to repair without a remote submission.
        assert_eq!(
            dry_run_action(&DryRun::Failed("HAOPAPER_MISSING_METRIC: m50_omp".into())),
            DryRunAction::Repair
        );
        assert_eq!(dry_run_action(&DryRun::TimedOut), DryRunAction::Repair);
    }

    /// End-to-end contract check on the shipped harness text, using a real interpreter.
    fn harness_self_check(missing: bool) {
        let Some(python) = find_local_python() else {
            eprintln!("跳过 harness 自检：本机没有可用 Python");
            return;
        };
        let root = std::env::temp_dir().join(format!("haopaper-harness-{}", new_id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(PYTHON_ENTRYPOINT), PYTHON_HARNESS).unwrap();
        let model = if missing {
            "def run(config):\n    return {'other_metric': 1.0}\n".to_owned()
        } else {
            [
                "def run(config):",
                "    out = config['parameters'].get('scale', 1)",
                "    return {",
                "        'success_rate_omp_m120': 0.5 * out,",
                "        'm50_omp': {'value': 40, 'sample_count': 8, 'conditions': {'M': 120}},",
                "    }",
                "",
                "def plot(config, values):",
                "    from pathlib import Path",
                "    Path(config['output_directory'], 'figures', 'curve.csv').write_text('a,b\\n1,2\\n', encoding='utf-8')",
                "",
            ]
            .join("\n")
        };
        std::fs::write(root.join(PYTHON_MODEL), model).unwrap();
        let output = root.join("out");
        let config = json!({
            "schema_version": 1, "run_id": "r", "attempt_id": "a", "shard_id": "s", "seed": 3,
            "parameters": {"scale": 2}, "experiment_id": "e1", "baseline": null,
            "output_directory": output.to_string_lossy(), "purpose": "validation",
            "metrics": [
                {"name": "success_rate_omp_m120", "unit": "ratio", "definition": "d", "direction": "maximize"},
                {"name": "m50_omp", "unit": "symbols", "definition": "d", "direction": "minimize"}
            ],
            "smoke": true, "device": ""
        });
        let report = run_local_dry(&python, &root, &config, Duration::from_secs(30));
        if missing {
            let DryRun::Failed(error) = &report else {
                panic!("缺失冻结指标必须失败，实际 {report:?}");
            };
            assert!(error.contains("HAOPAPER_MISSING_METRIC"), "{error}");
            assert!(error.contains("success_rate_omp_m120"), "错误必须点名缺失指标：{error}");
        } else {
            assert_eq!(report, DryRun::Passed, "实际 {report:?}");
            let result: Value =
                serde_json::from_slice(&std::fs::read(output.join("result.json")).unwrap()).unwrap();
            let names = result["metrics"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m["name"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>();
            assert_eq!(names, vec!["success_rate_omp_m120", "m50_omp"]);
            assert_eq!(result["metrics"][0]["value"], 1.0);
            assert_eq!(result["metrics"][0]["method"], "primary");
            assert_eq!(result["metrics"][1]["sample_count"], 8);
            assert_eq!(result["metrics"][1]["conditions"]["M"], 120);
            assert_eq!(result["run_id"], "r");
            assert_eq!(result["parameters"], json!({"scale": 2}));
            assert!(
                result["files"].as_array().unwrap().iter().any(|f| f == "figures/curve.csv"),
                "figures/ 目录应由 harness 创建并登记：{result}"
            );
            assert!(output.join("result.csv").is_file());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn harness_writes_every_frozen_metric() {
        harness_self_check(false);
    }

    #[test]
    fn harness_reports_a_missing_metric_by_name() {
        harness_self_check(true);
    }

    #[test]
    fn dry_result_validator_catches_metric_unit_mismatch() {
        let cfg = json!({"metrics": [{"name": "ber", "unit": "dimensionless"}]});
        let bad = br#"{"metrics": [{"name": "ber", "unit": "dB", "value": 0.01}]}"#;
        let err = validate_dry_result(&cfg, bad).unwrap_err();
        assert!(err.contains("ber") && err.contains("dimensionless") && err.contains("dB"), "{err}");
        let good = br#"{"metrics": [{"name": "ber", "unit": "dimensionless", "value": 0.01}]}"#;
        assert!(validate_dry_result(&cfg, good).is_ok());
    }

    fn new_id() -> String {
        haopaper_domain::new_id()
    }
}
