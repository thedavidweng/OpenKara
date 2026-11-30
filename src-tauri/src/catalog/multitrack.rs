use super::types::{CatalogError, PreviewStemRole, ResolvedMultitrack};
use std::collections::BTreeSet;

pub(super) fn invalid() -> CatalogError {
    CatalogError::SourceFailure {
        code: "invalid_resource".into(),
        message: "The source returned an invalid multitrack descriptor.".into(),
        retryable: false,
    }
}

pub(super) fn parse(value: serde_json::Value) -> Result<ResolvedMultitrack, CatalogError> {
    let resolved: ResolvedMultitrack = serde_json::from_value(value).map_err(|_| invalid())?;
    let mut ids = BTreeSet::new();
    let mut entries = BTreeSet::new();
    if resolved.container.format != "kit_mux_v1"
        || !(1..=8).contains(&resolved.stems.len())
        || !resolved
            .stems
            .iter()
            .any(|stem| stem.role == PreviewStemRole::Accompaniment)
    {
        return Err(invalid());
    }
    for stem in &resolved.stems {
        if stem.id.is_empty()
            || stem.id.len() > 32
            || !stem
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            || !ids.insert(&stem.id)
            || stem.entry_id == 0
            || !entries.insert(stem.entry_id)
            || !["ogg", "mp3", "m4a", "aac", "flac", "wav"].contains(&stem.file_extension.as_str())
        {
            return Err(invalid());
        }
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn descriptor() -> Value {
        json!({
            "container": {"format":"kit_mux_v1","url":"https://media.example/song.mux",
                "headers":{},"expires_at":null,"size_bytes":1000,"duration_ms":2000},
            "stems":[{"id":"accompaniment","entry_id":255,"role":"accompaniment",
                "label":null,"file_extension":"ogg","content_type":"audio/ogg","size_bytes":500}]
        })
    }

    #[test]
    fn validates_multitrack_boundaries_and_all_extensions() {
        let mut longest = descriptor();
        longest["stems"][0]["id"] = json!("a".repeat(32));
        assert!(parse(longest).is_ok());
        for extension in ["ogg", "mp3", "m4a", "aac", "flac", "wav"] {
            let mut value = descriptor();
            value["stems"][0]["file_extension"] = json!(extension);
            assert!(parse(value).is_ok());
        }
        let mut value = descriptor();
        for n in 1..8 {
            let mut stem = value["stems"][0].clone();
            stem["id"] = json!(format!("lead_{n}"));
            stem["entry_id"] = json!(n);
            stem["role"] = json!(if n == 1 {
                "backing_vocal"
            } else {
                "lead_vocal"
            });
            value["stems"].as_array_mut().unwrap().push(stem);
        }
        assert_eq!(parse(value.clone()).unwrap().stems.len(), 8);
        let ninth = value["stems"][0].clone();
        value["stems"].as_array_mut().unwrap().push(ninth);
        assert!(parse(value).is_err());
    }

    #[test]
    fn rejects_malformed_multitrack_descriptors() {
        for (pointer, invalid) in [
            ("/container/format", json!("zip")),
            ("/container/size_bytes", json!(-1)),
            ("/stems", json!([])),
            ("/stems/0/id", json!("")),
            ("/stems/0/id", json!("a".repeat(33))),
            ("/stems/0/id", json!("Lead")),
            ("/stems/0/id", json!("../lead")),
            ("/stems/0/entry_id", json!(0)),
            ("/stems/0/entry_id", json!(256)),
            ("/stems/0/role", json!("vocals")),
            ("/stems/0/role", json!("lead_vocal")),
            ("/stems/0/file_extension", json!("opus")),
            ("/stems/0/size_bytes", json!(-1)),
        ] {
            let mut value = descriptor();
            *value.pointer_mut(pointer).unwrap() = invalid;
            assert!(parse(value).is_err(), "{pointer}");
        }
        for field in ["id", "entry_id"] {
            let mut value = descriptor();
            let mut stem = value["stems"][0].clone();
            stem["id"] = json!("lead");
            stem["entry_id"] = json!(2);
            stem[field] = value["stems"][0][field].clone();
            value["stems"].as_array_mut().unwrap().push(stem);
            assert!(parse(value).is_err(), "duplicate {field}");
        }
    }
}
