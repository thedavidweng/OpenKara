use super::*;
use serde_json::{json, Value};

#[test]
fn metadata_namespace_character_references_match_literal_uri_only() {
    let document = |uri| {
        format!(
            r#"<tt xmlns:m="{uri}"><head><metadata>
        <m:agent xml:id="v1" type="person"><m:name>Alex</m:name></m:agent>
        </metadata></head><body><div><p begin="1s" m:agent="v1">Hello</p></div></body></tt>"#
        )
    };
    let literal = parse_ttml(&document("http://www.w3.org/ns/ttml#metadata")).unwrap();
    for uri in [
        "http://www.w3.org/ns/ttml&#x23;metadata",
        "http://www.w3.org/ns/ttml&#35;metadata",
    ] {
        assert_eq!(parse_ttml(&document(uri)).unwrap(), literal);
    }
    for uri in [
        "http://www.w3.org/ns/ttml&#35;other",
        "urn:extension",
        "http://www.w3.org/ns/ttml&amp;#35;metadata",
    ] {
        assert!(parse_ttml(&document(uri)).unwrap()[0].agent.is_none());
    }
}

#[test]
fn agent_namespaces_and_escaped_references_are_resolved() {
    let raw = r#"<tt xmlns:m="http://www.w3.org/ns/ttml#metadata" xmlns:ext="urn:extension">
    <head><metadata>
      <ext:agent xml:id="fake" type="person"><ext:name>Not a singer</ext:name></ext:agent>
      <m:agent xml:id="v1" type="person"><ext:name>Wrong</ext:name><m:name>Alex</m:name></m:agent>
      <m:agent xml:id="v2" type="person"/>
    </metadata></head><body><div>
      <p begin="1s" ext:agent="v1">No badge</p>
      <p begin="2s" m:agent="v1&#x20;v2">Both</p>
      <p begin="3s" m:agent="v1">Solo</p>
      <p begin="4s" xmlns:m="urn:extension" m:agent="v1">Rebound</p>
      <p begin="5s" m:agent="fake">Unknown</p>
    </div></body></tt>"#;
    let lines = parse_ttml(raw).unwrap();
    assert!(lines[0].agent.is_none());
    assert_eq!(
        lines[1].agent.as_ref().unwrap().slot,
        super::super::parser::LyricAgentSlot::Group
    );
    let solo = lines[2].agent.as_ref().unwrap();
    assert_eq!(solo.slot, super::super::parser::LyricAgentSlot::Singer1);
    assert_eq!(solo.label.as_deref(), Some("Alex"));
    assert!(lines[3].agent.is_none());
    assert_eq!(
        lines[4].agent.as_ref().unwrap().slot,
        super::super::parser::LyricAgentSlot::Other
    );
}

fn parse_agents(metadata: &str, body: &str) -> Vec<Value> {
    let ttml = format!(
        r#"<tt xmlns:ttm="http://www.w3.org/ns/ttml#metadata">
        <head><metadata>{metadata}</metadata></head><body><div>{body}</div></body></tt>"#
    );
    crate::lyrics::fetch::parse_lyrics_auto(&ttml)
        .unwrap()
        .iter()
        .map(|line| serde_json::to_value(line).unwrap())
        .collect()
}

#[test]
fn solo_agent_has_label_and_first_slot() {
    let lines = parse_agents(
        r#"<ttm:agent xml:id="solo" type="person"><ttm:name>Alex &amp; Sam</ttm:name></ttm:agent>"#,
        r#"<p begin="1s" ttm:agent="solo">Hello</p><p begin="2s">World</p>"#,
    );
    assert_eq!(
        lines[0]["agent"],
        json!({"id":"solo","label":"Alex & Sam","slot":"Singer1"})
    );
    assert!(lines[1].get("agent").is_none());
}

#[test]
fn duet_slots_follow_declarations_not_line_order_or_time() {
    let lines = parse_agents(
        r#"<ttm:agent xml:id="v2" type="person"/><ttm:agent xml:id="v1" type="person"/>"#,
        r#"<p begin="3s" ttm:agent="v2">First</p><p begin="1s" ttm:agent="v1">Second</p>"#,
    );
    assert_eq!(
        lines[0]["agent"],
        json!({"id":"v1","label":null,"slot":"Singer2"})
    );
    assert_eq!(
        lines[1]["agent"],
        json!({"id":"v2","label":null,"slot":"Singer1"})
    );
}

#[test]
fn multi_agent_and_declared_group_keep_identity_and_labels() {
    let lines = parse_agents(
        r#"<ttm:agent xml:id="g" type="group"><ttm:name>Choir</ttm:name></ttm:agent>
        <ttm:agent xml:id="v1" type="person"><ttm:name>Alex</ttm:name></ttm:agent>
        <ttm:agent xml:id="v2" type="person"><ttm:name>Sam</ttm:name></ttm:agent>
        <ttm:agent xml:id="other" type="other"><ttm:name>Narrator</ttm:name></ttm:agent>"#,
        "<p begin=\"1s\" ttm:agent=\" v1   v2 \">Both</p>\
         <p begin=\"2s\" ttm:agent=\"g\">Group</p>\
         <p begin=\"3s\" ttm:agent=\"other\">Spoken</p>",
    );
    assert_eq!(
        lines[0]["agent"],
        json!({"id":"v1 v2","label":"Alex / Sam","slot":"Group"})
    );
    assert_eq!(
        lines[1]["agent"],
        json!({"id":"g","label":"Choir","slot":"Group"})
    );
    assert_eq!(lines[2]["agent"]["slot"], "Other");
}

#[test]
fn unknown_empty_and_extra_person_refs_are_graceful() {
    let lines = parse_agents(
        r#"<ttm:agent xml:id="a" type="person"/><ttm:agent xml:id="b" type="person"/>
        <ttm:agent xml:id="c" type="person"/>"#,
        r#"<p begin="1s" ttm:agent="missing">Unknown</p>
        <p begin="2s" ttm:agent=" ">Empty</p>
        <p begin="3s" ttm:agent="a missing">Mixed</p>
        <p begin="4s" ttm:agent="c">Third</p>
        <p begin="5s" ttm:agent="a a">Same singer</p>"#,
    );
    assert_eq!(
        lines[0]["agent"],
        json!({"id":"missing","label":null,"slot":"Other"})
    );
    assert!(lines[1].get("agent").is_none());
    assert_eq!(
        lines[2]["agent"],
        json!({"id":"a missing","label":null,"slot":"Group"})
    );
    assert_eq!(lines[3]["agent"]["slot"], "Other");
    assert_eq!(lines[4]["agent"]["slot"], "Singer1");
}

#[test]
fn agent_coexists_with_word_bg_roman_and_section() {
    let body = r#"<p begin="1s" end="4s" ttm:agent="v1">
        <span begin="1s" end="2s">你<span ttm:role="x-roman">ni</span></span>
        <span begin="2s" end="3s">好<span ttm:role="x-roman">hao</span></span>
        <span ttm:role="x-bg"><span begin="2s" end="3s">Oh</span></span>
        </p>"#;
    let metadata = r#"<ttm:agent xml:id="v1" type="person"><ttm:name>Alex</ttm:name></ttm:agent>"#;
    let with_agent = parse_agents(metadata, body);
    let without_agent = parse_agents("", &body.replace(r#" ttm:agent="v1""#, ""));
    assert_eq!(with_agent[0]["agent"]["slot"], "Singer1");
    let mut stripped = with_agent[0].clone();
    stripped.as_object_mut().unwrap().remove("agent");
    assert_eq!(stripped, without_agent[0]);
    assert_eq!(stripped["text"], "你好");
    assert_eq!(stripped["roman"], "ni hao");
    assert_eq!(stripped["words"][1]["end_ms"], 3000);
    assert_eq!(stripped["bg_words"][0]["text"], "Oh");
}

#[test]
fn alternate_metadata_prefix_and_cdata_names_parse() {
    let ttml = r#"<tt xmlns:m="http://www.w3.org/ns/ttml#metadata">
        <head><metadata>
        <m:agent xml:id="v1" type="person">
        <m:name><![CDATA[ Alex & Sam ]]></m:name><m:name>Alias</m:name>
        </m:agent>
        </metadata></head><body><div song-part="chorus">
        <p begin="1s" m:agent="v1">Hello<span m:role="x-roman">hello</span></p>
        </div></body></tt>"#;
    let line = &parse_ttml(ttml).unwrap()[0];
    assert_eq!(
        line.agent.as_ref().unwrap().label.as_deref(),
        Some("Alex & Sam")
    );
    assert_eq!(line.section.as_deref(), Some("chorus"));
    assert_eq!(line.roman.as_deref(), Some("hello"));
    let json = serde_json::to_value(line).unwrap();
    assert_eq!(serde_json::from_value::<LyricLine>(json).unwrap(), *line);
}

#[test]
fn old_lyric_json_still_deserializes_and_agent_free_output_is_unchanged() {
    let old = json!({"time_ms":1000,"text":"Hello","words":null,"bg_words":null,"section":null,"roman":null});
    let line: LyricLine = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(serde_json::to_value(line).unwrap(), old);
}
