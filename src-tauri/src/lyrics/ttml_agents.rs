use std::collections::HashMap;

use quick_xml::events::BytesStart;

use super::parser::{LyricAgent, LyricAgentSlot};
use super::ttml_parser::nonempty_trimmed;

#[derive(Default)]
pub(super) struct Agents {
    declared: HashMap<String, LyricAgent>,
    current: Option<LyricAgent>,
    in_name: bool,
    name: String,
    person_count: usize,
}

impl Agents {
    pub fn on_start(&mut self, local: &str, start: &BytesStart<'_>) -> anyhow::Result<()> {
        match local {
            "agent" => {
                let mut id = None;
                let mut kind = String::new();
                for attr in start.attributes().flatten() {
                    if attr.key.as_ref() == "xml:id" {
                        id = nonempty_trimmed(&quick_xml::escape::unescape(&attr.value)?);
                    } else if attr.key.as_ref() == "type" {
                        kind = quick_xml::escape::unescape(&attr.value)?.into_owned();
                    }
                }
                self.current = id.filter(|id| !self.declared.contains_key(id)).map(|id| {
                    let slot = match kind.as_str() {
                        "person" => {
                            self.person_count += 1;
                            match self.person_count {
                                1 => LyricAgentSlot::Singer1,
                                2 => LyricAgentSlot::Singer2,
                                _ => LyricAgentSlot::Other,
                            }
                        }
                        "group" => LyricAgentSlot::Group,
                        _ => LyricAgentSlot::Other,
                    };
                    LyricAgent {
                        id,
                        label: None,
                        slot,
                    }
                });
            }
            "name" if self.current.is_some() => {
                self.in_name = true;
                self.name.clear();
            }
            _ => {}
        }
        Ok(())
    }

    pub fn push_text(&mut self, text: &str) {
        if self.in_name {
            self.name.push_str(text);
        }
    }

    pub fn push_reference(&mut self, reference: &str) -> anyhow::Result<()> {
        if self.in_name {
            self.name
                .push_str(&quick_xml::escape::unescape(&format!("&{reference};"))?);
        }
        Ok(())
    }

    pub fn on_end(&mut self, local: &str) {
        match local {
            "name" if self.in_name => {
                if let Some(agent) = self.current.as_mut() {
                    if agent.label.is_none() {
                        agent.label = nonempty_trimmed(&self.name);
                    }
                }
                self.in_name = false;
            }
            "agent" => {
                if let Some(agent) = self.current.take() {
                    self.declared.insert(agent.id.clone(), agent);
                }
                self.in_name = false;
            }
            _ => {}
        }
    }

    pub fn resolve(&self, refs: &str) -> Option<LyricAgent> {
        let mut ids = Vec::new();
        for id in refs.split_ascii_whitespace() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        let id = *ids.first()?;
        if ids.len() == 1 {
            return Some(
                self.declared
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| LyricAgent {
                        id: id.to_owned(),
                        label: None,
                        slot: LyricAgentSlot::Other,
                    }),
            );
        }
        let labels: Option<Vec<_>> = ids
            .iter()
            .map(|id| self.declared.get(*id)?.label.as_deref())
            .collect();
        Some(LyricAgent {
            id: ids.join(" "),
            label: labels.map(|labels| labels.join(" / ")),
            slot: LyricAgentSlot::Group,
        })
    }
}
