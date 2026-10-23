use crate::{ObjectRef, now};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const INTEGRITY_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Minor,
    Major,
    Critical,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Minor => "minor",
            Self::Major => "major",
            Self::Critical => "critical",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrityFinding {
    pub check: String,
    pub severity: Severity,
    pub message: String,
    #[serde(default)]
    pub record_refs: Vec<ObjectRef>,
    #[serde(default)]
    pub remediation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrityReport {
    pub schema_version: u32,
    pub project_id: String,
    pub run_id: String,
    pub research_revision: u32,
    pub created_at: String,
    pub passed: bool,
    pub findings: Vec<IntegrityFinding>,
    pub counts: BTreeMap<String, usize>,
}

impl IntegrityReport {
    pub fn new(project_id: &str, run_id: &str, research_revision: u32) -> Self {
        Self {
            schema_version: INTEGRITY_SCHEMA_VERSION,
            project_id: project_id.into(),
            run_id: run_id.into(),
            research_revision,
            created_at: now(),
            passed: true,
            findings: Vec::new(),
            counts: BTreeMap::new(),
        }
    }

    pub fn push(&mut self, finding: IntegrityFinding) {
        self.findings.push(finding);
    }

    pub fn finish(mut self) -> Self {
        self.passed = !self
            .findings
            .iter()
            .any(|finding| finding.severity == Severity::Critical);
        self.counts.clear();
        for finding in &self.findings {
            *self
                .counts
                .entry(finding.severity.label().into())
                .or_default() += 1;
        }
        self.findings.sort_by(|a, b| {
            b.severity
                .cmp(&a.severity)
                .then_with(|| a.check.cmp(&b.check))
                .then_with(|| a.message.cmp(&b.message))
        });
        self
    }
}
