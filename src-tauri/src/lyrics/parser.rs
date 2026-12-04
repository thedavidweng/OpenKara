use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WordToken {
    pub time_ms: u64,
    pub end_ms: u64,
    pub text: String,
    #[serde(default)]
    pub roman: Option<String>,
}

impl WordToken {
    pub fn new(time_ms: u64, end_ms: u64, text: impl Into<String>) -> Self {
        Self {
            time_ms,
            end_ms,
            text: text.into(),
            roman: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LyricAgentSlot {
    Singer1,
    Singer2,
    Group,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricAgent {
    pub id: String,
    pub label: Option<String>,
    pub slot: LyricAgentSlot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricLine {
    pub time_ms: u64,
    pub text: String,
    pub words: Option<Vec<WordToken>>,
    pub bg_words: Option<Vec<WordToken>>,
    pub section: Option<String>,
    pub roman: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<LyricAgent>,
}

pub fn has_word_tokens(lines: &[LyricLine]) -> bool {
    lines
        .iter()
        .any(|line| line.words.as_ref().is_some_and(|words| !words.is_empty()))
}

#[derive(Debug, Clone, Default)]
pub struct LrcMetadata {
    pub artist: Option<String>,
    pub title: Option<String>,
    pub album: Option<String>,
    pub offset_ms: Option<i64>,
}

pub fn parse_lrc_metadata(lrc: &str) -> LrcMetadata {
    let mut meta = LrcMetadata::default();
    for line in lrc.lines() {
        let line = line.trim();
        if let Some(stripped) = line.strip_prefix('[') {
            if let Some(close) = find_tag_close(stripped) {
                let tag = &stripped[..close];
                if let Some(value) = tag.strip_prefix("ar:") {
                    meta.artist = Some(value.trim().to_owned());
                } else if let Some(value) = tag.strip_prefix("ti:") {
                    meta.title = Some(value.trim().to_owned());
                } else if let Some(value) = tag.strip_prefix("al:") {
                    meta.album = Some(value.trim().to_owned());
                } else if let Some(value) = tag.strip_prefix("offset:") {
                    if let Ok(offset) = value.trim().parse::<i64>() {
                        meta.offset_ms = Some(offset);
                    }
                }
            }
        }
    }
    meta
}

/// Finds the `]` that closes a tag, skipping over balanced brackets inside its
/// value (e.g. `ti:Vision [Radio Edit]]`). Falls back to the last `]` when the
/// inner brackets never balance.
fn find_tag_close(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '[' => depth += 1,
            ']' if depth == 0 => return Some(i),
            ']' => depth -= 1,
            _ => {}
        }
    }
    s.rfind(']')
}

pub fn parse_lrc(lrc: &str) -> Result<Vec<LyricLine>> {
    let mut parsed_lines = Vec::new();

    for raw_line in lrc.lines() {
        let mut cursor = raw_line;
        let mut timestamps = Vec::new();

        while let Some(stripped) = cursor.strip_prefix('[') {
            let closing = stripped
                .find(']')
                .with_context(|| format!("missing closing ] in LRC line: {raw_line}"))?;
            let tag = &stripped[..closing];

            if let Some(timestamp_ms) = parse_timestamp_tag(tag)? {
                timestamps.push(timestamp_ms);
                cursor = &stripped[closing + 1..];
                continue;
            }

            timestamps.clear();
            break;
        }

        if timestamps.is_empty() {
            continue;
        }

        let trimmed = cursor.trim();
        let (lyric_text, words) = match parse_word_tokens(trimmed) {
            Some((plain, tokens)) => (plain, Some(tokens)),
            None => (trimmed.to_owned(), None),
        };

        for timestamp_ms in timestamps {
            parsed_lines.push(LyricLine {
                time_ms: timestamp_ms,
                text: lyric_text.clone(),
                words: words.clone(),
                bg_words: None,
                section: None,
                roman: None,
                agent: None,
            });
        }
    }

    parsed_lines.sort_by_key(|line| line.time_ms);
    Ok(parsed_lines)
}

pub fn parse_word_tokens(text: &str) -> Option<(String, Vec<WordToken>)> {
    if !text.contains('<') {
        return None;
    }

    let mut tokens: Vec<WordToken> = Vec::new();
    let mut plain = String::new();
    let mut remaining = text;

    while !remaining.is_empty() {
        if let Some(stripped) = remaining.strip_prefix('<') {
            if let Some(close) = stripped.find('>') {
                let tag = &stripped[..close];
                match parse_timestamp_tag(tag) {
                    Ok(Some(time_ms)) => {
                        let rest = &stripped[close + 1..];
                        let word_end = rest.find('<').unwrap_or(rest.len());
                        let word_text = &rest[..word_end];
                        plain.push_str(word_text);
                        tokens.push(WordToken::new(
                            time_ms,
                            time_ms, // will be fixed by fixup loop
                            word_text.to_owned(),
                        ));
                        remaining = &rest[word_end..];
                        continue;
                    }
                    _ => {
                        plain.push('<');
                        remaining = stripped;
                        continue;
                    }
                }
            } else {
                plain.push('<');
                remaining = stripped;
                continue;
            }
        } else {
            let next = remaining.find('<').unwrap_or(remaining.len());
            plain.push_str(&remaining[..next]);
            remaining = &remaining[next..];
        }
    }

    if tokens.is_empty() {
        return None;
    }

    // Fix up end_ms: use next word's start, or +500ms for the last word
    for i in 0..tokens.len() {
        if tokens[i].end_ms == tokens[i].time_ms {
            if i + 1 < tokens.len() {
                tokens[i].end_ms = tokens[i + 1].time_ms;
            } else {
                tokens[i].end_ms = tokens[i].time_ms + 500;
            }
        }
    }

    Some((plain, tokens))
}

fn parse_timestamp_tag(tag: &str) -> Result<Option<u64>> {
    let Some((minutes, remainder)) = tag.split_once(':') else {
        return Ok(None);
    };

    // Support both '.' and ':' as the seconds/fractional separator.
    // Also support bare "mm:ss" with no fractional part.
    let (seconds_str, fractional_opt) = if let Some((s, f)) = remainder.split_once('.') {
        (s, Some(f))
    } else if let Some((s, f)) = remainder.split_once(':') {
        (s, Some(f))
    } else {
        (remainder, None)
    };

    let Ok(minutes) = minutes.parse::<u64>() else {
        return Ok(None);
    };
    let Ok(seconds) = seconds_str.parse::<u64>() else {
        return Ok(None);
    };
    if seconds >= 60 {
        bail!("invalid LRC seconds value {seconds} in tag {tag}");
    }

    let fraction_ms = match fractional_opt {
        None => 0,
        Some(fractional) => {
            let Ok(frac_val) = fractional.parse::<u64>() else {
                return Ok(None);
            };
            match fractional.len() {
                1 => frac_val * 100,
                2 => frac_val * 10,
                3 => frac_val,
                _ => return Ok(None),
            }
        }
    };

    Ok(Some(minutes * 60_000 + seconds * 1_000 + fraction_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_lrc() {
        let lrc = "[ar:Test]\n[00:10.00]Hello world\n[00:20.50]Goodbye\n";
        let lines = parse_lrc(lrc).expect("should parse");
        assert_eq!(
            lines,
            vec![
                LyricLine {
                    time_ms: 10_000,
                    text: "Hello world".to_owned(),
                    words: None,
                    bg_words: None,
                    section: None,
                    roman: None,
                    agent: None,
                },
                LyricLine {
                    time_ms: 20_500,
                    text: "Goodbye".to_owned(),
                    words: None,
                    bg_words: None,
                    section: None,
                    roman: None,
                    agent: None,
                },
            ]
        );
    }

    #[test]
    fn parses_enhanced_lrc_with_word_tokens() {
        let lrc = "[00:12.00]<00:12.00>I <00:12.30>see <00:12.60>trees\n";
        let lines = parse_lrc(lrc).expect("should parse");
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert_eq!(line.time_ms, 12_000);
        assert_eq!(line.text, "I see trees");
        assert!(line.roman.is_none());
        assert_eq!(
            line.words,
            Some(vec![
                WordToken::new(12_000, 12_300, "I "),
                WordToken::new(12_300, 12_600, "see "),
                WordToken::new(12_600, 13_100, "trees"),
            ])
        );
    }

    #[test]
    fn parses_timestamp_without_fractional() {
        let ms = parse_timestamp_tag("01:05")
            .expect("should not error")
            .expect("should be Some");
        assert_eq!(ms, 65_000);
    }

    #[test]
    fn parses_timestamp_with_colon_separator() {
        let ms = parse_timestamp_tag("00:30:75")
            .expect("should not error")
            .expect("should be Some");
        assert_eq!(ms, 30_750);
    }

    #[test]
    fn mixed_standard_and_enhanced_lines() {
        let lrc = "[00:05.00]Plain line\n[00:10.00]<00:10.00>Word <00:10.50>two\n";
        let lines = parse_lrc(lrc).expect("should parse");
        assert_eq!(lines.len(), 2);

        assert_eq!(lines[0].text, "Plain line");
        assert!(lines[0].words.is_none());

        assert_eq!(lines[1].text, "Word two");
        assert!(lines[1].words.is_some());
        let words = lines[1].words.as_ref().unwrap();
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].text, "Word ");
        assert_eq!(words[0].time_ms, 10_000);
        assert_eq!(words[1].text, "two");
        assert_eq!(words[1].time_ms, 10_500);
    }

    #[test]
    fn parse_lrc_metadata_extracts_all_tags() {
        let lrc = "[ar:Beatles]\n[ti:Let It Be]\n[al:Let It Be]\n[offset:-500]\n[00:10.00]Lyrics\n";
        let meta = parse_lrc_metadata(lrc);
        assert_eq!(meta.artist.as_deref(), Some("Beatles"));
        assert_eq!(meta.title.as_deref(), Some("Let It Be"));
        assert_eq!(meta.album.as_deref(), Some("Let It Be"));
        assert_eq!(meta.offset_ms, Some(-500));
    }

    #[test]
    fn word_token_serializes_absent_roman_as_null() {
        let json = serde_json::to_value(WordToken::new(0, 100, "Look"))
            .expect("word token should serialize");
        assert_eq!(json["roman"], serde_json::Value::Null);
        assert_eq!(json["text"], "Look");
    }

    #[test]
    fn lyric_line_serializes_absent_roman_as_null() {
        let json = serde_json::to_value(LyricLine {
            time_ms: 1_000,
            text: "Hello".to_owned(),
            words: None,
            bg_words: None,
            section: None,
            roman: None,
            agent: None,
        })
        .expect("lyric line should serialize");
        assert_eq!(json["section"], serde_json::Value::Null);
        assert_eq!(json["roman"], serde_json::Value::Null);
    }

    #[test]
    fn parse_lrc_metadata_keeps_brackets_inside_values() {
        let lrc = "[ti:Vision [Radio Edit]]\n[ar:Artist]\n[al:Hits [Deluxe] [Remastered]]\n";
        let meta = parse_lrc_metadata(lrc);
        assert_eq!(meta.title.as_deref(), Some("Vision [Radio Edit]"));
        assert_eq!(meta.artist.as_deref(), Some("Artist"));
        assert_eq!(meta.album.as_deref(), Some("Hits [Deluxe] [Remastered]"));
    }

    #[test]
    fn parse_lrc_metadata_handles_unbalanced_brackets_in_values() {
        let meta = parse_lrc_metadata("[ti:Vision [Radio Edit]\n[ar:Artist][ti:Ignored]\n");
        assert_eq!(meta.title.as_deref(), Some("Vision [Radio Edit"));
        assert_eq!(meta.artist.as_deref(), Some("Artist"));
    }

    #[test]
    fn parse_lrc_metadata_returns_defaults_for_empty_input() {
        let meta = parse_lrc_metadata("");
        assert!(meta.artist.is_none());
        assert!(meta.title.is_none());
        assert!(meta.album.is_none());
        assert!(meta.offset_ms.is_none());
    }

    #[test]
    fn parse_lrc_metadata_ignores_non_metadata_lines() {
        let lrc = "[00:10.00]Hello\n[ar:Artist]\n[00:20.00]World\n";
        let meta = parse_lrc_metadata(lrc);
        assert_eq!(meta.artist.as_deref(), Some("Artist"));
        assert!(meta.title.is_none());
    }

    #[test]
    fn parse_lrc_metadata_ignores_invalid_offset() {
        let lrc = "[offset:not_a_number]\n";
        let meta = parse_lrc_metadata(lrc);
        assert!(meta.offset_ms.is_none());
    }

    #[test]
    fn parse_lrc_empty_input_returns_empty() {
        let lines = parse_lrc("").expect("should parse");
        assert!(lines.is_empty());
    }

    #[test]
    fn parse_lrc_metadata_lines_are_skipped_by_parse_lrc() {
        let lrc = "[ar:Artist]\n[ti:Title]\n[00:10.00]Actual lyric\n";
        let lines = parse_lrc(lrc).expect("should parse");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "Actual lyric");
    }

    #[test]
    fn parse_lrc_error_on_missing_closing_bracket() {
        let lrc = "[00:10.00 unclosed\n";
        let result = parse_lrc(lrc);
        assert!(result.is_err());
    }

    #[test]
    fn parse_lrc_multiple_timestamps_same_line() {
        let lrc = "[00:10.00][00:20.00]Repeated lyric\n";
        let lines = parse_lrc(lrc).expect("should parse");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].time_ms, 10_000);
        assert_eq!(lines[1].time_ms, 20_000);
        assert_eq!(lines[0].text, "Repeated lyric");
        assert_eq!(lines[1].text, "Repeated lyric");
    }

    #[test]
    fn parse_timestamp_tag_rejects_seconds_over_59() {
        let result = parse_timestamp_tag("00:61.00");
        assert!(result.is_err());
    }

    #[test]
    fn parse_timestamp_tag_returns_none_for_non_timestamp() {
        let result = parse_timestamp_tag("ar:Artist").expect("should not error");
        assert!(result.is_none());
    }

    #[test]
    fn parse_timestamp_tag_four_digit_fractional_returns_none() {
        let result = parse_timestamp_tag("00:10.1234").expect("should not error");
        assert!(result.is_none());
    }

    #[test]
    fn parse_word_tokens_returns_none_for_standard_text() {
        assert!(parse_word_tokens("no angle brackets").is_none());
    }

    #[test]
    fn parse_word_tokens_handles_unterminated_angle_bracket() {
        let result = parse_word_tokens("hello < world");
        assert!(result.is_none());
    }
}
