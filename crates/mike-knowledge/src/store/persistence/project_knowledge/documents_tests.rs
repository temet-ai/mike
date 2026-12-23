use serde_json::json;

use super::*;

fn scan_text(metadata: &Value) -> String {
    json!({"generation": 3, "documents": [{
        "relative_path": "a.md", "title": "A", "body": "text", "content_hash": "00",
        "kind": "note", "status": "active", "metadata": metadata,
    }]})
    .to_string()
}

#[test]
fn scan_input_keeps_the_metadata_of_a_document_as_it_was_sent() -> anyhow::Result<()> {
    let metadata = json!({"tags": ["a", {"b": null}], "weight": 1.5});
    let scan: ScanInput = serde_json::from_str(&scan_text(&metadata))?;
    assert_eq!(scan.generation, 3);
    assert_eq!(scan.documents[0].metadata, metadata);
    assert_eq!(scan.documents[0].body, "text");
    Ok(())
}

#[test]
fn unread_scan_with_metadata_over_the_limit_is_refused() -> anyhow::Result<()> {
    let metadata = json!({"tags": [[], [], []]});
    let size = metadata.to_string().len();
    let unread = || serde_json::from_str::<UnreadScan>(&scan_text(&metadata));
    assert!(unread()?.read(size).is_ok());
    assert!(
        unread()?
            .read(size - 1)
            .is_err_and(|why| why.contains("over the limit"))
    );
    Ok(())
}
