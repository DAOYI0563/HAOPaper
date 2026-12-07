//! Deterministic publication-ready statistical assets:
//! - Machine-readable CSV summary (`tables/metrics_summary.csv`) and raw shard table (`tables/raw_shards.csv`)
//! - Publication-grade CVD-safe vector SVG figures (`figures/fig_*.svg`) with 95% CI whiskers
//! - Standalone reproducible Python matplotlib script (`scripts/replot_figures.py`)
//!
//! Pure function of persisted `ResearchArchive`: zero I/O, zero clocks, zero randomness,
//! guaranteeing byte-for-byte deterministic `artifact::export` hashes.

use crate::{
    ExperimentAnalysis, ExperimentSummary, ResearchArchive, analyze_experiments,
    experiment_parameter_key,
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct GeneratedFigure {
    pub filename: String,
    pub title: String,
    pub caption: String,
    pub svg: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PublicationAssets {
    pub analysis: ExperimentAnalysis,
    pub metrics_summary_csv: String,
    pub raw_shards_csv: String,
    pub figures: Vec<GeneratedFigure>,
    pub replot_script_py: String,
}

const PALETTE: [&str; 4] = ["#0F5C6E", "#C4651D", "#4E46A6", "#2F7A53"];

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep && !out.is_empty() {
            out.push('_');
            prev_sep = true;
        }
    }
    let trimmed = out.trim_matches('_').to_owned();
    if trimmed.is_empty() {
        "metric".into()
    } else {
        trimmed.chars().take(48).collect()
    }
}

fn fmt_opt_f64(v: Option<f64>) -> String {
    match v {
        Some(n) if n.is_finite() => format!("{n:.6}"),
        _ => String::new(),
    }
}

fn fmt_tick(v: f64) -> String {
    let abs = v.abs();
    if abs == 0.0 {
        "0".into()
    } else if !(1e-3..1e5).contains(&abs) {
        format!("{v:.2e}")
    } else if abs >= 100.0 {
        format!("{v:.1}")
    } else if abs >= 1.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.4}")
    }
}

struct BarRow {
    label: String,
    mean: f64,
    ci_low: Option<f64>,
    ci_high: Option<f64>,
    se: Option<f64>,
    seeds: usize,
    is_baseline: bool,
}

fn render_comparison_svg(
    title: &str,
    metric_name: &str,
    unit: &str,
    direction: &str,
    rows: &[BarRow],
) -> String {
    let w = 760.0_f64;
    let h = 440.0_f64;
    let pad_l = 78.0_f64;
    let pad_r = 28.0_f64;
    let pad_t = 58.0_f64;
    let pad_b = 96.0_f64;
    let plot_w = w - pad_l - pad_r;
    let plot_h = h - pad_t - pad_b;

    let mut min_y = 0.0_f64;
    let mut max_y = f64::NEG_INFINITY;
    for r in rows {
        let lo = r
            .ci_low
            .or_else(|| r.se.map(|s| r.mean - s))
            .unwrap_or(r.mean);
        let hi = r
            .ci_high
            .or_else(|| r.se.map(|s| r.mean + s))
            .unwrap_or(r.mean);
        if lo < min_y {
            min_y = lo;
        }
        if hi > max_y {
            max_y = hi;
        }
        if r.mean < min_y {
            min_y = r.mean;
        }
        if r.mean > max_y {
            max_y = r.mean;
        }
    }
    if !max_y.is_finite() || (max_y - min_y).abs() < 1e-12 {
        max_y = min_y + 1.0;
    } else {
        let span = max_y - min_y;
        max_y += span * 0.14;
        if min_y < 0.0 {
            min_y -= span * 0.10;
        }
    }
    let y_of = |v: f64| -> f64 { pad_t + plot_h - ((v - min_y) / (max_y - min_y)) * plot_h };
    let zero_y = y_of(0.0).clamp(pad_t, pad_t + plot_h);

    let mut svg = String::with_capacity(4096);
    svg.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" role=\"img\" aria-label=\"{}\">\n",
        xml_escape(title)
    ));
    svg.push_str(
        "<style>\
        .bg{fill:#FFFFFF}\
        .title{font:600 15px 'Segoe UI',Arial,sans-serif;fill:#152126}\
        .sub{font:400 11.5px 'Segoe UI',Arial,sans-serif;fill:#55646B}\
        .axis{stroke:#47555C;stroke-width:1.1}\
        .grid{stroke:#E2E7E4;stroke-width:0.9;stroke-dasharray:3 3}\
        .tick{font:400 11px 'Cascadia Mono',Consolas,monospace;fill:#47555C}\
        .cat{font:500 11.5px 'Segoe UI',Arial,sans-serif;fill:#1E2D33}\
        .val{font:600 10.5px 'Cascadia Mono',Consolas,monospace;fill:#152126}\
        .err{stroke:#152126;stroke-width:1.4}\
        </style>\n",
    );
    svg.push_str(&format!("<rect class=\"bg\" width=\"{w}\" height=\"{h}\"/>\n"));
    let dir_hint = match direction {
        "minimize" => "lower is better",
        "maximize" => "higher is better",
        _ => "descriptive",
    };
    let y_label = if unit.trim().is_empty() {
        format!("{metric_name} ({dir_hint})")
    } else {
        format!("{metric_name} [{unit}] ({dir_hint})")
    };
    svg.push_str(&format!(
        "<text class=\"title\" x=\"{pad_l}\" y=\"26\">{}</text>\n",
        xml_escape(title)
    ));
    svg.push_str(&format!(
        "<text class=\"sub\" x=\"{pad_l}\" y=\"44\">Y-axis: {} · Bars show equal-weight seed means; whiskers show 95% CI (when assumptions met) or +/- 1 SE</text>\n",
        xml_escape(&y_label)
    ));

    // Horizontal gridlines and Y ticks (5 steps)
    for i in 0..=4 {
        let frac = i as f64 / 4.0;
        let val = min_y + (max_y - min_y) * frac;
        let y = y_of(val);
        svg.push_str(&format!(
            "<line class=\"grid\" x1=\"{pad_l:.1}\" y1=\"{y:.1}\" x2=\"{:.1}\" y2=\"{y:.1}\"/>\n",
            pad_l + plot_w
        ));
        svg.push_str(&format!(
            "<text class=\"tick\" x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"end\">{}</text>\n",
            pad_l - 8.0,
            y + 3.5,
            xml_escape(&fmt_tick(val))
        ));
    }

    // Axes
    svg.push_str(&format!(
        "<line class=\"axis\" x1=\"{pad_l:.1}\" y1=\"{pad_t:.1}\" x2=\"{pad_l:.1}\" y2=\"{:.1}\"/>\n",
        pad_t + plot_h
    ));
    svg.push_str(&format!(
        "<line class=\"axis\" x1=\"{pad_l:.1}\" y1=\"{zero_y:.1}\" x2=\"{:.1}\" y2=\"{zero_y:.1}\"/>\n",
        pad_l + plot_w
    ));

    let n = rows.len().max(1) as f64;
    let slot = plot_w / n;
    let bar_w = (slot * 0.54).clamp(24.0, 74.0);

    for (idx, row) in rows.iter().enumerate() {
        let cx = pad_l + slot * (idx as f64 + 0.5);
        let x = cx - bar_w / 2.0;
        let y_val = y_of(row.mean);
        let top = y_val.min(zero_y);
        let bh = (y_val - zero_y).abs().max(1.5);
        let color = if !row.is_baseline {
            PALETTE[0]
        } else {
            PALETTE[(idx % (PALETTE.len() - 1)) + 1]
        };

        svg.push_str(&format!(
            "<rect x=\"{x:.1}\" y=\"{top:.1}\" width=\"{bar_w:.1}\" height=\"{bh:.1}\" rx=\"3\" fill=\"{color}\" fill-opacity=\"0.88\"/>\n"
        ));

        // 95% CI or +/- SE whisker
        let bounds = match (row.ci_low, row.ci_high) {
            (Some(lo), Some(hi)) => Some((lo, hi)),
            _ => row.se.map(|s| (row.mean - s, row.mean + s)),
        };
        let label_y = if let Some((lo, hi)) = bounds {
            let y_lo = y_of(lo).clamp(pad_t, pad_t + plot_h);
            let y_hi = y_of(hi).clamp(pad_t, pad_t + plot_h);
            svg.push_str(&format!(
                "<line class=\"err\" x1=\"{cx:.1}\" y1=\"{y_lo:.1}\" x2=\"{cx:.1}\" y2=\"{y_hi:.1}\"/>\n\
                 <line class=\"err\" x1=\"{:.1}\" y1=\"{y_lo:.1}\" x2=\"{:.1}\" y2=\"{y_lo:.1}\"/>\n\
                 <line class=\"err\" x1=\"{:.1}\" y1=\"{y_hi:.1}\" x2=\"{:.1}\" y2=\"{y_hi:.1}\"/>\n",
                cx - 6.0,
                cx + 6.0,
                cx - 6.0,
                cx + 6.0
            ));
            y_hi.min(top) - 6.0
        } else {
            top - 6.0
        };

        svg.push_str(&format!(
            "<text class=\"val\" x=\"{cx:.1}\" y=\"{:.1}\" text-anchor=\"middle\">{}</text>\n",
            label_y.max(pad_t + 10.0),
            xml_escape(&fmt_tick(row.mean))
        ));

        let short_label: String = if row.label.chars().count() > 22 {
            format!("{}…", row.label.chars().take(21).collect::<String>())
        } else {
            row.label.clone()
        };
        svg.push_str(&format!(
            "<text class=\"cat\" x=\"{cx:.1}\" y=\"{:.1}\" text-anchor=\"middle\">{}</text>\n",
            pad_t + plot_h + 22.0,
            xml_escape(&short_label)
        ));
        svg.push_str(&format!(
            "<text class=\"tick\" x=\"{cx:.1}\" y=\"{:.1}\" text-anchor=\"middle\">n={} seeds</text>\n",
            pad_t + plot_h + 38.0,
            row.seeds
        ));
    }

    svg.push_str(&format!(
        "<text class=\"sub\" x=\"{pad_l}\" y=\"{:.1}\">Generated deterministically by HAOPaper from persisted shard receipts · replot via scripts/replot_figures.py</text>\n",
        h - 16.0
    ));
    svg.push_str("</svg>\n");
    svg
}

fn render_replot_script() -> String {
    r##"#!/usr/bin/env python3
"""
HAOPaper Reproducible Publication Figure Script
Reads `tables/metrics_summary.csv` generated from verified simulation shards and
exports publication-grade PDF / SVG / PNG figures (IEEE single-column 3.5in / double-column 7.16in).

Usage:
    uv run --with matplotlib python scripts/replot_figures.py
"""
from __future__ import annotations

import csv
import pathlib
from collections import defaultdict

import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt

PALETTE = ["#0F5C6E", "#C4651D", "#4E46A6", "#2F7A53"]

plt.rcParams.update({
    "font.family": "sans-serif",
    "font.size": 8.5,
    "axes.titlesize": 9.5,
    "axes.labelsize": 8.5,
    "xtick.labelsize": 7.5,
    "ytick.labelsize": 7.5,
    "axes.spines.top": False,
    "axes.spines.right": False,
    "pdf.fonttype": 42,
    "ps.fonttype": 42,
})


def load_summary(csv_path: pathlib.Path):
    groups = defaultdict(list)
    with csv_path.open("r", encoding="utf-8", newline="") as f:
        for row in csv.DictReader(f):
            if not row.get("mean"):
                continue
            key = (row["experiment_id"], row["metric"], row.get("unit", ""), row.get("direction", ""))
            groups[key].append(row)
    return groups


def main() -> None:
    root = pathlib.Path(__file__).resolve().parent.parent
    csv_path = root / "tables" / "metrics_summary.csv"
    out_dir = root / "figures" / "replot"
    out_dir.mkdir(parents=True, exist_ok=True)
    if not csv_path.is_file():
        raise SystemExit(f"Missing summary table: {csv_path}")

    groups = load_summary(csv_path)
    if not groups:
        print("No numeric experiment summaries in tables/metrics_summary.csv yet.")
        return

    for (exp_id, metric, unit, direction), rows in sorted(groups.items()):
        labels = [r["method_or_baseline"] for r in rows]
        means = [float(r["mean"]) for r in rows]
        yerr_lo, yerr_hi = [], []
        has_err = False
        for r, m in zip(rows, means):
            if r.get("ci_lower") and r.get("ci_upper"):
                yerr_lo.append(max(0.0, m - float(r["ci_lower"])))
                yerr_hi.append(max(0.0, float(r["ci_upper"]) - m))
                has_err = True
            elif r.get("seed_se"):
                se = abs(float(r["seed_se"]))
                yerr_lo.append(se)
                yerr_hi.append(se)
                has_err = True
            else:
                yerr_lo.append(0.0)
                yerr_hi.append(0.0)

        fig_w = 3.5 if len(rows) <= 4 else 7.16
        fig, ax = plt.subplots(figsize=(fig_w, 2.6))
        colors = [PALETTE[i % len(PALETTE)] for i in range(len(rows))]
        xs = list(range(len(rows)))
        ax.bar(xs, means, width=0.58, color=colors, alpha=0.9, edgecolor="none")
        if has_err:
            ax.errorbar(xs, means, yerr=[yerr_lo, yerr_hi], fmt="none", ecolor="#152126", elinewidth=1.0, capsize=3)
        ax.set_xticks(xs)
        ax.set_xticklabels(labels, rotation=15 if len(rows) > 3 else 0, ha="right" if len(rows) > 3 else "center")
        ax.set_ylabel(f"{metric} [{unit}]" if unit else metric)
        ax.set_title(f"{exp_id}: {metric} ({direction or 'descriptive'})")
        ax.grid(axis="y", linestyle="--", alpha=0.35)
        fig.tight_layout()

        stem = "".join(c.lower() if c.isalnum() else "_" for c in f"{exp_id}_{metric}").strip("_")
        for ext in ("pdf", "svg", "png"):
            fig.savefig(out_dir / f"fig_{stem}.{ext}", dpi=300, bbox_inches="tight")
        plt.close(fig)
        print(f"Saved figures/replot/fig_{stem}.{{pdf,svg,png}}")


if __name__ == "__main__":
    main()
"##
    .to_owned()
}

pub fn build_publication_assets(archive: &ResearchArchive) -> PublicationAssets {
    let analysis = analyze_experiments(&archive.records);

    let mut summary_csv = String::from(
        "experiment_id,method_or_baseline,metric,unit,direction,parameters_json,seed_count,sample_count,mean,seed_se,ci_lower,ci_upper,ci_level,ci_method,ci_unavailable_reason\n",
    );
    let mut raw_csv = String::from(
        "experiment_id,method_or_baseline,metric,unit,seed,value,within_shard_se,sample_count,source_record_id,source_revision\n",
    );

    // Group numeric metrics by (experiment_id, metric_name) to render comparison SVGs
    type FigKey = (String, String);
    let mut fig_groups: BTreeMap<FigKey, (String, String, Vec<BarRow>)> = BTreeMap::new();

    for exp in &analysis.experiments {
        let param_str = experiment_parameter_key(&exp.parameters);
        for metric in &exp.metrics {
            let method_label = exp
                .baseline
                .clone()
                .filter(|b| !b.trim().is_empty())
                .unwrap_or_else(|| {
                    if metric.method.trim().is_empty() {
                        "proposed".into()
                    } else {
                        metric.method.clone()
                    }
                });

            let (ci_lo, ci_hi, ci_level, ci_method) = match &metric.confidence_interval {
                Some(ci) => (
                    fmt_opt_f64(Some(ci.lower)),
                    fmt_opt_f64(Some(ci.upper)),
                    format!("{:.2}", ci.level),
                    ci.method.clone(),
                ),
                None => (String::new(), String::new(), String::new(), String::new()),
            };

            summary_csv.push_str(&format!(
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
                csv_escape(&exp.experiment_id),
                csv_escape(&method_label),
                csv_escape(&metric.name),
                csv_escape(&metric.unit),
                csv_escape(&metric.direction),
                csv_escape(&param_str),
                metric.seed_count,
                metric
                    .sample_count
                    .map(|n| n.to_string())
                    .unwrap_or_default(),
                fmt_opt_f64(metric.mean),
                fmt_opt_f64(metric.seed_standard_error),
                ci_lo,
                ci_hi,
                ci_level,
                csv_escape(&ci_method),
                csv_escape(metric.interval_unavailable_reason.as_deref().unwrap_or("")),
            ));

            for obs in &metric.observations {
                raw_csv.push_str(&format!(
                    "{},{},{},{},{},{},{},{},{},{}\n",
                    csv_escape(&exp.experiment_id),
                    csv_escape(&method_label),
                    csv_escape(&metric.name),
                    csv_escape(&metric.unit),
                    obs.seed,
                    fmt_opt_f64(obs.value),
                    fmt_opt_f64(obs.standard_error),
                    obs.sample_count.map(|n| n.to_string()).unwrap_or_default(),
                    csv_escape(&obs.source.id),
                    obs.source.revision,
                ));
            }

            if let Some(mean) = metric.mean.filter(|m| m.is_finite()) {
                let row_label = if param_str == "{}" {
                    method_label.clone()
                } else {
                    format!("{method_label} {param_str}")
                };
                let entry = fig_groups
                    .entry((exp.experiment_id.clone(), metric.name.clone()))
                    .or_insert_with(|| (metric.unit.clone(), metric.direction.clone(), Vec::new()));
                entry.2.push(BarRow {
                    label: row_label,
                    mean,
                    ci_low: metric.confidence_interval.as_ref().map(|c| c.lower),
                    ci_high: metric.confidence_interval.as_ref().map(|c| c.upper),
                    se: metric.seed_standard_error,
                    seeds: metric.seed_count,
                    is_baseline: exp.baseline.is_some(),
                });
            }
        }
    }

    let mut figures = Vec::new();
    for ((exp_id, metric_name), (unit, direction, rows)) in fig_groups {
        if rows.is_empty() {
            continue;
        }
        let stem = slugify(&format!("{exp_id}_{metric_name}"));
        let filename = format!("figures/fig_{stem}.svg");
        let title = format!("{exp_id} — {metric_name}");
        let caption = format!(
            "Experiment `{exp_id}` comparison on `{metric_name}`{} across {} method/condition series (source: `tables/metrics_summary.csv`).",
            if unit.is_empty() {
                String::new()
            } else {
                format!(" ({unit})")
            },
            rows.len()
        );
        let svg = render_comparison_svg(&title, &metric_name, &unit, &direction, &rows);
        figures.push(GeneratedFigure {
            filename,
            title,
            caption,
            svg,
        });
    }

    PublicationAssets {
        analysis,
        metrics_summary_csv: summary_csv,
        raw_shards_csv: raw_csv,
        figures,
        replot_script_py: render_replot_script(),
    }
}

/// Helper to summarize baseline coverage across an ExperimentAnalysis for audit/UI checks.
pub fn summarize_baseline_coverage(exps: &[ExperimentSummary]) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for exp in exps {
        let label = exp
            .baseline
            .clone()
            .unwrap_or_else(|| "proposed".to_owned());
        let entry = map.entry(exp.experiment_id.clone()).or_default();
        if !entry.contains(&label) {
            entry.push(label);
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use serde_json::json;

    #[test]
    fn builds_deterministic_svg_csv_and_replot_script_for_method_and_baseline() {
        let manifest = SimulationManifest {
            contract_version: CONTRACT_VERSION,
            id: "m1".into(),
            project_id: "p1".into(),
            run_id: "r1".into(),
            attempt_id: "a1".into(),
            research_revision: 1,
            theory_ref: ObjectRef { id: "t1".into(), revision: 1 },
            experiment_ref: ObjectRef { id: "e1".into(), revision: 1 },
            code_ref: ObjectRef { id: "c1".into(), revision: 1 },
            git_commit: Some("deadbeef".into()),
            purpose: "validation".into(),
            proof_obligation_refs: vec![],
            language: "python".into(),
            target_id: "gpu1".into(),
            runtime_profile_id: "py".into(),
            runtime_version: "3.12".into(),
            executable: "python3".into(),
            uv_executable: Some("uv".into()),
            environment_directory: "/tmp/env".into(),
            environment_setup_revision: 1,
            dependencies: vec![],
            dependency_snapshot: "numpy==2.0".into(),
            required_toolboxes: vec![],
            entrypoint: "run.py".into(),
            test_entrypoint: "test.py".into(),
            parameter_space: json!({}),
            seeds: vec![1, 2, 3],
            baseline_implementations: vec![],
            shards: vec![
                SimulationShard { id: "s1".into(), seed: 1, parameters: json!({"snr": 4}), experiment_id: "exp1".into(), baseline: None },
                SimulationShard { id: "s2".into(), seed: 2, parameters: json!({"snr": 4}), experiment_id: "exp1".into(), baseline: None },
                SimulationShard { id: "s3".into(), seed: 1, parameters: json!({"snr": 4}), experiment_id: "exp1".into(), baseline: Some("base_mmse".into()) },
                SimulationShard { id: "s4".into(), seed: 2, parameters: json!({"snr": 4}), experiment_id: "exp1".into(), baseline: Some("base_mmse".into()) },
            ],
            metrics: vec![MetricDefinition { name: "ber".into(), unit: "".into(), definition: "bit error rate".into(), direction: "minimize".into() }],
            cpu: 4,
            memory_mb: 8192,
            gpu_devices: vec!["0".into()],
            expected_outputs: vec!["result.json".into()],
            operation_timeout_seconds: 45,
            heartbeat_seconds: 3,
            result_schema: 1,
            owner: JobOwner { run_id: "r1".into(), instance_id: "i1".into(), generation: 1 },
        };

        let make_shard = |id: &str, shard_id: &str, seed: u64, method: &str, val: f64| Record {
            id: id.into(),
            project_id: "p1".into(),
            run_id: Some("r1".into()),
            branch_id: None,
            revision: 1,
            research_revision: 1,
            kind: "simulation_shard".into(),
            title: id.into(),
            body: json!({
                "manifest_id": "m1",
                "receipt": {"state": "succeeded", "attempt_id": "a1"},
                "result": {
                    "schema_version": 1,
                    "run_id": "r1",
                    "attempt_id": "a1",
                    "shard_id": shard_id,
                    "seed": seed,
                    "parameters": {"snr": 4},
                    "metrics": [{
                        "name": "ber",
                        "unit": "",
                        "value": val,
                        "standard_error": 0.001,
                        "sample_count": 1000,
                        "method": method,
                        "conditions": {"independent_seeds": true, "normal_seed_means": true}
                    }],
                    "files": [],
                    "notes": []
                }
            }),
            evidence_kind: EvidenceKind::Simulation,
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: Some("a1".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
        };

        let archive = ResearchArchive {
            format_version: 1,
            snapshot_id: "snap1".into(),
            snapshot_at: "2026-01-01T00:00:00Z".into(),
            project: Project {
                id: "p1".into(),
                title: "Test".into(),
                brief: "Brief".into(),
                revision: 1,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                archived: false,
                active_run_id: "r1".into(),
                run_mode: RunMode::default(),
            },
            run: ResearchRun {
                id: "r1".into(),
                project_id: "p1".into(),
                research_revision: 1,
                stage: Stage::SimulationReview,
                status: RunStatus::Running,
                reason: None,
                outcome: None,
                iteration_count: 1,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
                owner_id: "i1".into(),
                owner_generation: 1,
                handed_off: false,
                recovery_pending: false,
                usage: Usage::default(),
            },
            records: vec![
                Record {
                    id: "res1".into(),
                    project_id: "p1".into(),
                    run_id: Some("r1".into()),
                    branch_id: None,
                    revision: 1,
                    research_revision: 1,
                    kind: "simulation_result".into(),
                    title: "Result".into(),
                    body: json!({"manifest": manifest}),
                    evidence_kind: EvidenceKind::Simulation,
                    applicability: Applicability::Current,
                    source_refs: vec![],
                    attempt_id: Some("a1".into()),
                    created_at: "2026-01-01T00:00:00Z".into(),
                },
                make_shard("sh1", "s1", 1, "proposed", 0.012),
                make_shard("sh2", "s2", 2, "proposed", 0.014),
                make_shard("sh3", "s3", 1, "base_mmse", 0.031),
                make_shard("sh4", "s4", 2, "base_mmse", 0.035),
            ],
            branches: vec![],
            pivot_decisions: vec![],
            artifacts: vec![],
            tasks: vec![],
            attempts: vec![],
            revisions: vec![],
            messages: vec![],
            checkpoints: vec![],
        };

        let a = build_publication_assets(&archive);
        let b = build_publication_assets(&archive);
        assert_eq!(a, b);
        assert_eq!(a.figures.len(), 1);
        assert!(a.figures[0].svg.contains("<svg"));
        assert!(a.figures[0].svg.contains("base_mmse"));
        assert!(a.metrics_summary_csv.contains("proposed"));
        assert!(a.metrics_summary_csv.contains("base_mmse"));
        assert!(a.raw_shards_csv.contains("sh4"));
        assert!(a.replot_script_py.contains("matplotlib"));
    }
}
