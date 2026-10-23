use haopaper_literature::{
    mineru::{CanonicalBlock, ParseOptions, inspect_quality, unpack},
    search::normalize,
};
use serde_json::json;
use std::io::Write;

#[test]
fn reference_tail_stops_before_appendices() {
    let root = tempfile::tempdir().unwrap();
    let text = "# Paper\n\nA sufficiently long introduction about finite sample estimates and their mathematical assumptions.\n\n## References\n\nAlpha (2020). First source.\n\nZeta (2024). Last reference.\n\n## Appendix\n\nThis proof is not a bibliography item.\n";
    let blocks = vec![CanonicalBlock {
        id: "p1-b1".into(),
        page: 1,
        kind: "text".into(),
        text: text.into(),
        raw: json!({}),
    }];
    let quality = inspect_quality(text, &blocks, &root.path().to_path_buf());
    let tail = quality.references_tail.unwrap();
    assert!(tail.contains("Zeta (2024)"));
    assert!(!tail.contains("Appendix"));
    assert!(!tail.contains("This proof"));
    assert!(
        quality.requires_review,
        "automatic syntax checks do not prove source fidelity"
    );
}

#[test]
fn corrupted_text_and_missing_images_are_not_quality_success() {
    let root = tempfile::tempdir().unwrap();
    let quality = inspect_quality(
        "# Incomplete\nBad \u{fffd} text\n![Figure](images/missing.png)\n$$ x=1",
        &[],
        &root.path().to_path_buf(),
    );
    assert!(!quality.passed_automatic_checks);
    assert!(quality.issues.len() >= 4);
}

#[test]
fn parser_refuses_archive_traversal() {
    let root = tempfile::tempdir().unwrap();
    let archive = root.path().join("source.zip");
    let file = std::fs::File::create(&archive).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    writer
        .start_file("../escape.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    writer.write_all(b"untrusted").unwrap();
    writer.finish().unwrap();
    assert!(unpack(&archive, &root.path().join("out")).is_err());
    assert!(!root.path().join("escape.txt").exists());
}

#[test]
fn abstract_metadata_does_not_claim_full_text_or_invent_missing_year() {
    let paper=normalize("semantic_scholar",json!({"paperId":"id-1","title":"An actual metadata result","abstract":"A brief abstract","authors":[],"externalIds":{},"url":"https://example.org/paper"})).unwrap().unwrap();
    assert_eq!(paper.evidence_scope, "metadata_and_abstract");
    assert_eq!(paper.year, None);
    assert_eq!(paper.doi, None);
    assert!(paper.pdf_urls.is_empty());
    assert!(
        ParseOptions {
            model: "vlm".into(),
            ocr: false,
            language: "en".into(),
            pages: None
        }
        .validate()
        .is_err()
    );
}

#[test]
fn sciverse_metadata_keeps_scope_and_identity_fields() {
    let paper = normalize(
        "sciverse",
        json!({
            "doc_id": "sv-42",
            "title": "SciVerse result",
            "authors": [{"name": "A. Researcher"}],
            "year": 2026,
            "doi": "https://doi.org/10.1234/Example",
            "abstract": "A searchable abstract",
            "pdf_url": "https://example.test/paper.pdf",
            "venue": "Example Journal"
        }),
    )
    .unwrap()
    .unwrap();
    assert_eq!(paper.source, "sciverse");
    assert_eq!(paper.source_id, "sv-42");
    assert_eq!(paper.doi.as_deref(), Some("10.1234/example"));
    assert_eq!(paper.evidence_scope, "metadata_and_abstract");
    assert_eq!(paper.authors, vec!["A. Researcher"]);
    assert_eq!(paper.pdf_urls, vec!["https://example.test/paper.pdf"]);
}
