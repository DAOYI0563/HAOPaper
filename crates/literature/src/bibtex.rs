//! BibTeX 导入导出（吸收自 Agentero，MIT）。
//!
//! 来源：`crates/agentero-core/src/features/paper/analyze/refs/{bib,latex}.rs`
//! 上游 commit：56344e7552f7e55fff9008f0715a41154c96ec43（upstream Agentero）
//! 改写：BTreeMap 确定性排序、错误与标识符惯例对齐 HAOPaper、增加
//! `entry_to_paper` / `paper_to_bibtex` 映射与往返测试。详见 THIRD_PARTY.md。

use crate::search::Paper;
use haopaper_domain::now;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct BibEntry {
    pub key: String,
    /// 条目类型，小写：article / inproceedings / book / misc 等。
    pub kind: String,
    /// 小写字段名 → 纯文本值（TeX 标记已剥离）。
    pub fields: BTreeMap<String, String>,
}

impl BibEntry {
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.get(name).map(String::as_str)
    }
}

/// 最小括号感知 BibTeX 解析器（不做完整 TeX 展开，原始字段尽力保留）。
pub fn parse(input: &str) -> Vec<BibEntry> {
    let bytes = input.as_bytes();
    let mut entries = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'@' {
            i += 1;
            continue;
        }
        i += 1;
        let kind_start = i;
        while i < bytes.len() && (bytes[i] as char).is_ascii_alphabetic() {
            i += 1;
        }
        let kind = input[kind_start..i].to_ascii_lowercase();
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || (bytes[i] != b'{' && bytes[i] != b'(') {
            continue;
        }
        let closer = if bytes[i] == b'{' { b'}' } else { b')' };
        i += 1;
        if kind == "comment" || kind == "preamble" || kind == "string" {
            i = skip_balanced(bytes, i, closer);
            continue;
        }
        // 条目 key 到第一个逗号为止。
        let key_start = i;
        while i < bytes.len() && bytes[i] != b',' && bytes[i] != closer {
            i += 1;
        }
        let key = input[key_start..i].trim().to_string();
        if i < bytes.len() && bytes[i] == b',' {
            i += 1;
        }
        let mut fields = BTreeMap::new();
        loop {
            while i < bytes.len() && ((bytes[i] as char).is_whitespace() || bytes[i] == b',') {
                i += 1;
            }
            if i >= bytes.len() || bytes[i] == closer {
                if i < bytes.len() {
                    i += 1;
                }
                break;
            }
            let name_start = i;
            while i < bytes.len() && bytes[i] != b'=' && bytes[i] != closer {
                i += 1;
            }
            if i >= bytes.len() || bytes[i] != b'=' {
                continue;
            }
            let name = input[name_start..i].trim().to_ascii_lowercase();
            i += 1;
            let (value, next) = parse_value(input, bytes, i, closer);
            i = next;
            if !name.is_empty() && !value.is_empty() {
                fields.insert(name, value);
            }
        }
        if !key.is_empty() {
            entries.push(BibEntry { key, kind, fields });
        }
    }
    entries
}

/// 单个字段值，含 `"a" # "b"` 拼接。返回（纯文本，下一索引）。
fn parse_value(input: &str, bytes: &[u8], mut i: usize, closer: u8) -> (String, usize) {
    let mut parts: Vec<String> = Vec::new();
    loop {
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        match bytes[i] {
            b'{' => {
                let start = i + 1;
                let end = skip_balanced(bytes, start, b'}');
                parts.push(input[start..end.saturating_sub(1)].to_string());
                i = end;
            }
            b'"' => {
                let start = i + 1;
                let mut depth = 0usize;
                let mut j = start;
                while j < bytes.len() {
                    match bytes[j] {
                        b'{' => depth += 1,
                        b'}' => depth = depth.saturating_sub(1),
                        b'"' if depth == 0 => break,
                        _ => {}
                    }
                    j += 1;
                }
                parts.push(input[start..j].to_string());
                i = (j + 1).min(bytes.len());
            }
            _ => {
                let start = i;
                while i < bytes.len()
                    && bytes[i] != b','
                    && bytes[i] != closer
                    && bytes[i] != b'#'
                    && !(bytes[i] as char).is_whitespace()
                {
                    i += 1;
                }
                parts.push(input[start..i].to_string());
            }
        }
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'#' {
            i += 1;
            continue;
        }
        break;
    }
    (strip_tex(&parts.join("")), i)
}

/// 跳过平衡的 `{…}` / `(…)` 组；`i` 从开括号之后开始。返回闭括号之后的下标。
fn skip_balanced(bytes: &[u8], mut i: usize, closer: u8) -> usize {
    let opener = if closer == b'}' { b'{' } else { b'(' };
    let mut depth = 1usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' {
            i += 2;
            continue;
        }
        if b == opener {
            depth += 1;
        } else if b == closer {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    i
}

/// 剥离 TeX 标记为可读纯文本：去掉注释、命令与花括号，保留命令参数与常见转义。
pub fn strip_tex(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        match c {
            '%' => {
                // 行注释（`\%` 在 '\\' 分支处理）。
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            '\\' => {
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                let n = bytes[i] as char;
                if n.is_ascii_alphabetic() {
                    let start = i;
                    while i < bytes.len() && (bytes[i] as char).is_ascii_alphabetic() {
                        i += 1;
                    }
                    let cmd = &input[start..i];
                    if i < bytes.len() && bytes[i] == b'*' {
                        i += 1;
                    }
                    if cmd == "newblock" || cmd == "penalty" {
                        out.push(' ');
                        while i < bytes.len() && (bytes[i] as char).is_ascii_digit() {
                            i += 1;
                        }
                    }
                } else {
                    if matches!(n, '%' | '&' | '_' | '$' | '#' | '{' | '}') {
                        out.push(n);
                    } else if n == '~' || n == ' ' {
                        out.push(' ');
                    }
                    i += 1;
                }
            }
            '{' | '}' => i += 1,
            '~' => {
                out.push(' ');
                i += 1;
            }
            _ => {
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    collapse_ws(&out)
}

fn collapse_ws(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 按 `and` 切分作者字段，"Last, First" → "First Last"。
pub fn split_authors(field: &str) -> Vec<String> {
    field
        .split(" and ")
        .map(|a| {
            let a = a.trim();
            match a.split_once(',') {
                Some((last, first)) => {
                    let first = first.trim();
                    let last = last.trim();
                    if first.is_empty() {
                        last.to_string()
                    } else {
                        format!("{first} {last}")
                    }
                }
                None => a.to_string(),
            }
        })
        .filter(|a| !a.is_empty() && a != "others")
        .collect()
}

/// 首个可信出版年份（1900–2099，不取嵌在更长数字里的片段）。
pub fn extract_year(text: &str) -> Option<u32> {
    let b = text.as_bytes();
    for i in 0..b.len().saturating_sub(3) {
        if !(b[i] as char).is_ascii_digit() {
            continue;
        }
        if i > 0 && (b[i - 1] as char).is_ascii_digit() {
            continue;
        }
        if b.len() > i + 4 && (b[i + 4] as char).is_ascii_digit() {
            continue;
        }
        if b[i..i + 4].iter().all(|c| (*c as char).is_ascii_digit()) {
            let year: u32 = text[i..i + 4].parse().ok()?;
            if (1900..=2099).contains(&year) {
                return Some(year);
            }
        }
    }
    None
}

fn take_token(text: &str, start: usize, extra: fn(char) -> bool) -> String {
    let mut out = String::new();
    for c in text[start..].chars() {
        if c.is_ascii_alphanumeric() || extra(c) {
            out.push(c);
        } else {
            break;
        }
    }
    while out.ends_with(['.', ',', ';', ':', '}', ')']) {
        out.pop();
    }
    out
}

/// DOI：`doi.org/…`、`doi:…` 或裸 `10.xxxx/…` 片段。
pub fn extract_doi(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    for marker in ["doi.org/", "doi:", "doi: "] {
        if let Some(pos) = lower.find(marker) {
            let candidate = take_token(text, pos + marker.len(), |c| {
                matches!(c, '.' | '/' | '-' | '_' | '(' | ')' | ':' | ';' | '<' | '>')
            });
            if candidate.starts_with("10.") && candidate.contains('/') {
                return Some(candidate);
            }
        }
    }
    let mut search = 0;
    while let Some(rel) = lower[search..].find("10.") {
        let pos = search + rel;
        let boundary = pos == 0 || !(lower.as_bytes()[pos - 1] as char).is_ascii_alphanumeric();
        if boundary {
            let candidate = take_token(text, pos, |c| {
                matches!(c, '.' | '/' | '-' | '_' | '(' | ')' | ':' | ';')
            });
            if candidate.contains('/') && candidate.len() > 7 {
                return Some(candidate);
            }
        }
        search = pos + 3;
    }
    None
}

/// arXiv id：`arXiv:2101.00001v2` 或 `arxiv.org/abs/…`（保留版本后缀）。
pub fn extract_arxiv_id(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    for marker in ["arxiv.org/abs/", "arxiv.org/pdf/", "arxiv:"] {
        if let Some(pos) = lower.find(marker) {
            let candidate = take_token(text, pos + marker.len(), |c| matches!(c, '.' | '/' | '-'));
            if candidate.len() >= 7 {
                return Some(candidate);
            }
        }
    }
    None
}

/// `\url{…}` / `\href{…}{…}` 目标，否则第一个 `http(s)://…` 片段。
pub fn extract_url(text: &str) -> Option<String> {
    for marker in ["\\url{", "\\href{"] {
        if let Some(pos) = text.find(marker) {
            let start = pos + marker.len();
            if let Some(end_rel) = text[start..].find('}') {
                let url = text[start..start + end_rel].trim();
                if !url.is_empty() {
                    return Some(url.to_string());
                }
            }
        }
    }
    for scheme in ["https://", "http://"] {
        if let Some(pos) = text.find(scheme) {
            let url = take_token(text, pos, |c| {
                !c.is_whitespace() && !matches!(c, '}' | '{' | '"' | '\'' | '>' | '<')
            });
            if url.len() > scheme.len() {
                return Some(url);
            }
        }
    }
    None
}

/// 去掉形如 `v3` 的 arXiv 版本后缀。
pub fn strip_arxiv_version(id: &str) -> &str {
    let id = id.trim();
    if let Some(pos) = id.rfind('v')
        && pos > 0
        && id[pos + 1..].chars().all(|c| c.is_ascii_digit())
        && !id[pos + 1..].is_empty()
    {
        return &id[..pos];
    }
    id
}

/// 第一作者姓氏（"Last, First" 或 "First Last"）。
pub fn first_author_family(authors: &[String]) -> Option<String> {
    let first = authors.first()?.trim();
    if first.is_empty() {
        return None;
    }
    if let Some((family, _)) = first.split_once(',') {
        return Some(family.trim().to_string());
    }
    first.split_whitespace().last().map(|s| s.to_string())
}

/// BibTeX 条目 → HAOPaper 文献候选。身份识别走既有 PaperSearchService，
/// 这里只做字段级映射；`identity_verified` 一律为 false。
pub fn entry_to_paper(entry: &BibEntry) -> Option<Paper> {
    let title = entry.field("title")?.to_string();
    let authors = entry
        .field("author")
        .map(split_authors)
        .unwrap_or_default();
    let year = entry
        .field("year")
        .and_then(|y| y.trim().parse().ok())
        .or_else(|| extract_year(&title));
    let venue = entry
        .field("journal")
        .or_else(|| entry.field("booktitle"))
        .or_else(|| entry.field("publisher"))
        .map(str::to_string);
    let doi = entry.field("doi").and_then(extract_doi);
    let url = entry.field("url").map(str::to_string);
    let arxiv_hint = entry
        .field("eprint")
        .filter(|_| {
            entry
                .field("archiveprefix")
                .is_none_or(|p| p.eq_ignore_ascii_case("arxiv"))
        })
        .map(|e| format!("arXiv:{e}"));
    let arxiv_id = arxiv_hint
        .as_deref()
        .and_then(extract_arxiv_id)
        .or_else(|| url.as_deref().and_then(extract_arxiv_id));

    let (source, source_id, resolved_url) = if let Some(id) = arxiv_id.as_deref() {
        let base = strip_arxiv_version(id);
        (
            "arxiv".to_string(),
            base.to_string(),
            format!("https://arxiv.org/abs/{base}"),
        )
    } else if let Some(doi) = doi.as_deref() {
        (
            "doi".to_string(),
            format!("doi:{doi}"),
            format!("https://doi.org/{doi}"),
        )
    } else {
        (
            "bibtex".to_string(),
            entry.key.clone(),
            url.clone().unwrap_or_default(),
        )
    };

    Some(Paper {
        source,
        source_id,
        title,
        authors,
        year,
        doi: doi.clone(),
        pmid: None,
        url: resolved_url,
        abstract_text: entry.field("abstract").map(str::to_string),
        pdf_urls: url
            .iter()
            .filter(|u| u.ends_with(".pdf"))
            .cloned()
            .collect(),
        venue,
        evidence_scope: "bibtex_entry".to_string(),
        retrieved_at: now(),
        identity_verified: false,
        raw: json!(entry.fields),
    })
}

fn brace_value(value: &str) -> String {
    format!("{{{}}}", value.replace('\\', "\\\\").replace('%', "\\%"))
}

/// HAOPaper 文献 → BibTeX 条目（导出用）。
pub fn paper_to_bibtex(paper: &Paper) -> String {
    let family = first_author_family(&paper.authors)
        .unwrap_or_else(|| "ref".to_string())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let key = match paper.year {
        Some(year) => format!("{family}{year}"),
        None => family,
    };
    let mut lines = vec![format!("@article{{{key},")];
    lines.push(format!("  title = {},", brace_value(&paper.title)));
    if !paper.authors.is_empty() {
        let author = paper
            .authors
            .iter()
            .map(|a| match a.rsplit_once(' ') {
                Some((first, family)) => format!("{family}, {first}"),
                None => a.clone(),
            })
            .collect::<Vec<_>>()
            .join(" and ");
        lines.push(format!("  author = {},", brace_value(&author)));
    }
    if let Some(year) = paper.year {
        lines.push(format!("  year = {{{year}}},"));
    }
    if let Some(venue) = &paper.venue {
        lines.push(format!("  journal = {},", brace_value(venue)));
    }
    if let Some(doi) = &paper.doi {
        lines.push(format!("  doi = {},", brace_value(doi)));
    }
    if !paper.url.is_empty() {
        lines.push(format!("  url = {},", brace_value(&paper.url)));
    }
    lines.push("}".to_string());
    lines.join("\n")
}

/// 条目列表 → BibTeX 文本（导出用）。
pub fn entries_to_bibtex(entries: &[BibEntry]) -> String {
    entries
        .iter()
        .map(|e| {
            let key = e.key.clone();
            let kind = if e.kind.is_empty() {
                "misc".to_string()
            } else {
                e.kind.clone()
            };
            let mut lines = vec![format!("@{kind}{{{key},")];
            for (name, value) in &e.fields {
                lines.push(format!("  {name} = {},", brace_value(value)));
            }
            lines.push("}".to_string());
            lines.join("\n")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
% a comment line
@comment{ignore me {nested}}
@article{vaswani2017,
  title   = {Attention Is {A}ll You Need},
  author  = {Vaswani, Ashish and Shazeer, Noam and others},
  year    = 2017,
  journal = "Advances in NeurIPS",
  doi     = {10.5555/3295222},
  eprint  = {1706.03762},
  archiveprefix = {arXiv},
}
@inproceedings{he2016deep,
  title={Deep Residual Learning},
  author={He, Kaiming},
  booktitle={CVPR},
  year={2016}
}
"#;

    #[test]
    fn parses_entries_and_fields() {
        let entries = parse(SAMPLE);
        assert_eq!(entries.len(), 2);
        let e = &entries[0];
        assert_eq!(e.key, "vaswani2017");
        assert_eq!(e.kind, "article");
        assert_eq!(e.fields["title"], "Attention Is All You Need");
        assert_eq!(e.fields["year"], "2017");
        assert_eq!(e.fields["journal"], "Advances in NeurIPS");
        assert_eq!(e.fields["eprint"], "1706.03762");
        assert_eq!(entries[1].key, "he2016deep");
        assert_eq!(entries[1].fields["booktitle"], "CVPR");
    }

    #[test]
    fn splits_authors() {
        let authors = split_authors("Vaswani, Ashish and Shazeer, Noam and others");
        assert_eq!(authors, vec!["Ashish Vaswani", "Noam Shazeer"]);
    }

    #[test]
    fn strips_tex_markup() {
        let s = strip_tex("\\emph{Attention} is {A}ll you \\newblock need % trailing");
        assert_eq!(s, "Attention is All you need");
    }

    #[test]
    fn extracts_identifiers() {
        let t = "A. Vaswani et al. Attention. In NeurIPS, 2017. doi:10.5555/3295222 arXiv:1706.03762v5";
        assert_eq!(extract_year(t), Some(2017));
        assert_eq!(extract_doi(t).as_deref(), Some("10.5555/3295222"));
        assert_eq!(extract_arxiv_id(t).as_deref(), Some("1706.03762v5"));
        assert_eq!(strip_arxiv_version("1706.03762v5"), "1706.03762");
    }

    #[test]
    fn ignores_page_ranges_for_year() {
        assert_eq!(extract_year("pages 11731–11783, 2020."), Some(2020));
        assert_eq!(extract_year("pp. 123-145"), None);
    }

    #[test]
    fn maps_entry_to_paper() {
        let entries = parse(SAMPLE);
        let paper = entry_to_paper(&entries[0]).expect("article maps");
        assert_eq!(paper.source, "arxiv");
        assert_eq!(paper.source_id, "1706.03762");
        assert_eq!(paper.title, "Attention Is All You Need");
        assert_eq!(paper.authors, vec!["Ashish Vaswani", "Noam Shazeer"]);
        assert_eq!(paper.year, Some(2017));
        assert_eq!(paper.doi.as_deref(), Some("10.5555/3295222"));
        assert!(!paper.identity_verified);
        assert_eq!(paper.evidence_scope, "bibtex_entry");

        let paper2 = entry_to_paper(&entries[1]).expect("inproceedings maps");
        assert_eq!(paper2.source, "bibtex");
        assert_eq!(paper2.source_id, "he2016deep");
        assert_eq!(paper2.venue.as_deref(), Some("CVPR"));
    }

    #[test]
    fn export_round_trips() {
        let entries = parse(SAMPLE);
        let text = entries_to_bibtex(&entries);
        assert_eq!(text.matches('@').count(), 2);
        let reparsed = parse(&text);
        assert_eq!(reparsed.len(), 2);
        assert_eq!(reparsed[0].fields["title"], "Attention Is All You Need");
        assert_eq!(reparsed[1].fields["booktitle"], "CVPR");
    }

    #[test]
    fn paper_exports_to_bibtex() {
        let entries = parse(SAMPLE);
        let paper = entry_to_paper(&entries[0]).unwrap();
        let text = paper_to_bibtex(&paper);
        assert!(text.starts_with("@article{vaswani2017,"), "{text}");
        let reparsed = parse(&text);
        assert_eq!(reparsed.len(), 1);
        assert_eq!(reparsed[0].fields["title"], "Attention Is All You Need");
        assert_eq!(reparsed[0].fields["doi"], "10.5555/3295222");
    }
}
