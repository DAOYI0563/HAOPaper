use super::*;
use regex::Regex;
use std::sync::OnceLock;

fn markers() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\[ref:([0-9a-fA-F-]{36})@([0-9]+)\]").unwrap())
}
fn tokens() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"(?:SRC|R)[0-9]+").unwrap())
}
fn boundary(text: &str, start: usize, end: usize) -> bool {
    let ascii_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    !text[..start].chars().next_back().is_some_and(ascii_word)
        && !text[end..].chars().next().is_some_and(ascii_word)
}
pub(super) fn stable_refs(text: &str) -> Vec<ObjectRef> {
    markers()
        .captures_iter(text)
        .filter_map(|c| {
            Some(ObjectRef {
                id: c[1].into(),
                revision: c[2].parse().ok()?,
            })
        })
        .collect()
}
pub(super) fn input_text(text: &str, aliases: &BTreeMap<String, ObjectRef>) -> String {
    markers()
        .replace_all(text, |c: &regex::Captures<'_>| {
            let reference = ObjectRef {
                id: c[1].into(),
                revision: c[2].parse().unwrap_or(0),
            };
            aliases
                .iter()
                .find(|(_, r)| **r == reference)
                .map(|(key, _)| key.clone())
                .unwrap_or_else(|| c[0].into())
        })
        .into_owned()
}
pub(super) fn output_text(text: &str, aliases: &BTreeMap<String, ObjectRef>) -> Result<String> {
    let mut result = String::new();
    let mut offset = 0;
    for token in tokens()
        .find_iter(text)
        .filter(|m| m.as_str().starts_with("SRC") && boundary(text, m.start(), m.end()))
    {
        result.push_str(&text[offset..token.start()]);
        let reference = aliases
            .get(token.as_str())
            .context("正文使用了输入中不存在的 SRC 引用标识")?;
        result.push_str(&format!("[ref:{}@{}]", reference.id, reference.revision));
        offset = token.end();
    }
    result.push_str(&text[offset..]);
    Ok(result)
}
pub(super) fn canonicalize_output(
    value: &mut Value,
    aliases: &BTreeMap<String, ObjectRef>,
) -> Result<()> {
    match value {
        Value::String(text) => *text = output_text(text, aliases)?,
        Value::Array(values) => {
            for child in values {
                canonicalize_output(child, aliases)?;
            }
        }
        Value::Object(values) => {
            for (key, child) in values {
                // Original quotations and executable files keep their literal bytes.
                if !["quote", "source_quote", "quoted_text", "files", "code"]
                    .contains(&key.as_str())
                {
                    canonicalize_output(child, aliases)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

impl Engine {
    pub(super) fn prepare_reference_context(
        &self,
        task: &ResearchTask,
        input: &mut Value,
    ) -> Result<()> {
        match input {
            Value::Object(map) => {
                if map.contains_key("body") && map.contains_key("kind") && map.contains_key("title")
                {
                    if let Some(reference) = map
                        .get("ref")
                        .and_then(|r| serde_json::from_value::<ObjectRef>(r.clone()).ok())
                    {
                        let record = self.store.record(&task.project_id, &reference)?;
                        let context = self.legacy_reference_context(&record)?;
                        if !context.is_null() {
                            map.insert("legacy_reference_context".into(), context);
                        }
                    }
                }
                for (key, child) in map.iter_mut() {
                    if key != "legacy_reference_context" {
                        self.prepare_reference_context(task, child)?;
                    }
                }
            }
            Value::Array(values) => {
                for child in values {
                    self.prepare_reference_context(task, child)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn legacy_reference_context(&self, record: &Record) -> Result<Value> {
        let text = record.body.to_string();
        let used = tokens()
            .find_iter(&text)
            .filter(|m| !m.as_str().starts_with("SRC") && boundary(&text, m.start(), m.end()))
            .map(|m| m.as_str().to_owned())
            .collect::<BTreeSet<_>>();
        if used.is_empty() {
            return Ok(Value::Null);
        }
        let mut traces = vec![];
        if record.kind == "debate" {
            if let Ok(session) = serde_json::from_value::<DebateSession>(record.body.clone()) {
                traces.extend(
                    session
                        .turns
                        .into_iter()
                        .map(|turn| (turn.phase, turn.trace_ref)),
                );
                traces.push(("judgment".into(), session.judge_trace));
            }
        } else {
            for reference in record.source_refs.iter().rev() {
                if let Ok(source) = self.store.record(&record.project_id, reference) {
                    if source.kind == "model_trace" {
                        traces.push(("body".into(), reference.clone()));
                        break;
                    }
                }
            }
        }
        let mut contexts = vec![];
        for (part, trace) in traces {
            let aliases = self
                .store
                .reference_aliases_for_trace(&record.project_id, &trace)?;
            let mut entries = BTreeMap::new();
            for (alias, reference) in aliases.into_iter().filter(|(a, _)| used.contains(a)) {
                let description = if let Ok(source) =
                    self.store.record(&record.project_id, &reference)
                {
                    json!({"ref":reference,"kind":source.kind,"title":source.title,"evidence_scope":source.body["evidence_scope"]})
                } else if let Ok(source) = self.store.artifact(&record.project_id, &reference.id) {
                    json!({"ref":reference,"kind":source.kind,"title":source.original_name})
                } else {
                    continue;
                };
                entries.insert(alias, description);
            }
            if !entries.is_empty() {
                contexts.push(json!({"part":part,"trace_ref":trace,"aliases":entries}));
            }
        }
        Ok(if contexts.is_empty() {
            Value::Null
        } else {
            json!(contexts)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prose_citations_survive_a_different_alias_order_without_changing_math_variables() {
        let reference = ObjectRef {
            id: new_id(),
            revision: 2,
        };
        let original = BTreeMap::from([("SRC1".into(), reference.clone())]);
        let stored = output_text("SRC1的结论与R1风险变量不同", &original).unwrap();
        assert_eq!(stable_refs(&stored), vec![reference.clone()]);
        let next = BTreeMap::from([("SRC8".into(), reference)]);
        assert_eq!(input_text(&stored, &next), "SRC8的结论与R1风险变量不同");
        assert!(output_text("SRC99指出", &original).is_err());
        assert_eq!(
            output_text("MY_SRC1 = 2", &original).unwrap(),
            "MY_SRC1 = 2"
        );
    }
}
