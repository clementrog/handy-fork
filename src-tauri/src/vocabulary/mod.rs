//! Optional, local vocabulary. Recording snapshots never wait for Onadit or disk.
mod corrections;
mod reader;

use reader::Export;
pub use reader::VocabularyCache;
use regex::Regex;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

pub const WHISPER_PROMPT_TOKENS: usize = 223;

#[derive(Clone, Deserialize)]
pub struct Correction {
    heard: String,
    replacement: String,
    languages: Vec<String>,
    model_family: String,
    scope: String,
    status: String,
}

/// Strip controls and reject syntax that could act as a prompt or special token.
pub fn sanitize_name(value: &str) -> Option<String> {
    let clean: String = value.chars().filter(|c| !c.is_control() && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    static NAME: OnceLock<Regex> = OnceLock::new();
    let name = NAME.get_or_init(|| {
        Regex::new(r"^[\p{L}\p{M}\p{N}&+'’ʼ .-]+$").expect("constant name pattern")
    });
    if clean.is_empty() || clean.chars().count() > 96 || !name.is_match(&clean) {
        return None;
    }
    Some(clean)
}

/// Lowest priority first. Manual spellings always override shared spellings.
pub struct VocabularySnapshot {
    manual: Vec<String>,
    terms: Vec<String>,
    rules: Vec<Correction>,
    // Filled once with the loaded Whisper model's tokenizer, before ASR.
    // Mode 1 always uses the full frozen terms, independent of ASR packing.
    packed: OnceLock<Vec<String>>,
}

impl VocabularySnapshot {
    pub fn capture(cache: &VocabularyCache, manual: &[String], exclusions: &[String]) -> Self {
        Self::merge(cache.snapshot(), manual, exclusions)
    }

    fn merge(shared: Option<Export>, manual: &[String], exclusions: &[String]) -> Self {
        let manual: Vec<String> = manual
            .iter()
            .filter_map(|s| sanitize_name(s))
            .take(1024)
            .collect();
        let manual_keys: HashSet<_> = manual.iter().map(|s| s.to_lowercase()).collect();
        let mut excluded: HashSet<_> = exclusions.iter().map(|s| s.to_lowercase()).collect();
        let mut terms = Vec::new();
        let mut rules = Vec::new();
        if let Some(mut shared) = shared {
            excluded.extend(shared.exclusions.iter().map(|s| s.to_lowercase()));
            excluded.extend(
                shared
                    .legacy_managed
                    .iter()
                    .map(|s| s.to_lowercase())
                    .filter(|s| !manual_keys.contains(s)),
            );
            shared.entries.sort_by_key(|e| e.last_seen);
            for entry in shared.entries {
                let Some(name) = sanitize_name(&entry.canonical) else {
                    continue;
                };
                if excluded.contains(&name.to_lowercase()) {
                    continue;
                }
                if !manual_keys.contains(&name.to_lowercase()) {
                    terms.push(name);
                }
                rules.extend(entry.corrections);
            }
        }
        terms.extend(manual.iter().cloned());
        let mut seen = HashSet::new();
        terms.retain(|name| seen.insert(name.to_lowercase()));
        // Seed rules are data. They are active only for names in this snapshot,
        // so a deleted name or missing shared export cannot resurrect a spelling.
        rules.extend(
            serde_json::from_str::<Vec<Correction>>(include_str!("corrections.json"))
                .unwrap_or_default(),
        );
        let spellings: HashMap<_, _> = terms
            .iter()
            .map(|name| (name.to_lowercase(), name.clone()))
            .collect();
        rules.retain_mut(|rule| {
            if let Some(replacement) = spellings.get(&rule.replacement.to_lowercase()) {
                rule.replacement.clone_from(replacement);
                true
            } else {
                false
            }
        });
        Self {
            manual,
            terms,
            rules,
            packed: OnceLock::new(),
        }
    }

    pub fn manual_words(&self) -> &[String] {
        &self.manual
    }

    pub fn whisper_prompt(&self, model: &transcribe_cpp::Model) -> Option<String> {
        let selected = self.packed.get_or_init(|| {
            pack(&self.terms, |text| {
                model.tokenize(text).map(|tokens| tokens.len())
            })
        });
        (!selected.is_empty()).then(|| selected.join(", "))
    }

    pub fn correct(&self, text: &str, language: Option<&str>, family: &str) -> String {
        corrections::apply(text, &self.rules, language, family)
    }

    /// Substitute an explicit vocabulary placeholder only in local Mode 1.
    /// A provider label alone is insufficient: custom providers can point to cloud.
    pub fn mode1_prompt(
        &self,
        prompt: &str,
        prompt_id: &str,
        provider_id: &str,
        base_url: &str,
    ) -> String {
        if prompt_id != "mode1_cleanup"
            || provider_id == "anthropic"
            || !local_endpoint(base_url)
            || !prompt.contains("${vocabulary}")
        {
            return prompt.into();
        }
        let data = serde_json::to_string(&self.terms).unwrap_or_else(|_| "[]".into());
        prompt.replace("${vocabulary}", &data)
    }
}

fn local_endpoint(base_url: &str) -> bool {
    reqwest::Url::parse(base_url).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some_and(|host| {
                host.eq_ignore_ascii_case("localhost")
                    || host
                        .trim_matches(['[', ']'])
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback())
            })
    })
}

fn pack<E>(terms: &[String], mut tokens: impl FnMut(&str) -> Result<usize, E>) -> Vec<String> {
    let mut selected = terms.to_vec();
    while !selected.is_empty() {
        // This is the exact normalization transcribe-cpp applies to initial_prompt.
        let prompt = format!(" {}", selected.join(", ").trim());
        match tokens(&prompt) {
            Ok(count) if count <= WHISPER_PROMPT_TOKENS => return selected,
            Ok(_) => {
                selected.remove(0);
            }
            Err(_) => return Vec::new(), // no guessed character budget on failure
        }
    }
    selected
}

/// Remember removals separately, and allow an explicit manual re-add to restore a name.
pub fn remember_deletions(previous: &[String], next: &[String], exclusions: &mut Vec<String>) {
    let next_keys: HashSet<_> = next.iter().map(|s| s.to_lowercase()).collect();
    exclusions.extend(
        previous
            .iter()
            .filter(|s| !next_keys.contains(&s.to_lowercase()))
            .map(|s| s.to_lowercase()),
    );
    exclusions.retain(|s| !next_keys.contains(&s.to_lowercase()));
    exclusions.sort();
    exclusions.dedup();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }
    fn shared() -> Export {
        serde_json::from_value(serde_json::json!({
            "schema_version":1,"generation":"fixture","revision":1,"generated_at":100,"expires_at":200,
            "legacy_managed":["Deleted Name"],"exclusions":["Hidden"],
            "entries":[
                {"canonical":"NEBULA","kind":"project","sources":["a"],"last_seen":1,"corrections":[]},
                {"canonical":"Deleted Name","kind":"project","sources":["a"],"last_seen":2,"corrections":[]},
                {"canonical":"Hidden","kind":"project","sources":["a"],"last_seen":3,"corrections":[]},
                {"canonical":"Orbit Desk","kind":"project","sources":["a"],"last_seen":4,"corrections":[]}
            ]
        })).unwrap()
    }

    #[test]
    fn merge_manual_spellings_and_both_generations_of_deletions() {
        let snapshot = VocabularySnapshot::merge(
            Some(shared()),
            &strings(&["Nebula", "Manual"]),
            &strings(&["Orbit Desk"]),
        );
        assert_eq!(snapshot.terms, strings(&["Nebula", "Manual"]));
        let restored = VocabularySnapshot::merge(Some(shared()), &strings(&["Deleted Name"]), &[]);
        assert!(restored.terms.contains(&"Deleted Name".into()));
        assert_eq!(
            VocabularySnapshot::merge(None, &strings(&["Manual"]), &[]).terms,
            strings(&["Manual"])
        );
        let mut excluded = Vec::new();
        remember_deletions(
            &strings(&["Two Words", "Kept"]),
            &strings(&["Kept"]),
            &mut excluded,
        );
        assert_eq!(excluded, strings(&["two words"]));
        remember_deletions(&[], &strings(&["Two Words"]), &mut excluded);
        assert!(excluded.is_empty());
    }

    #[test]
    fn exported_rules_follow_manual_spelling_and_cannot_restore_deleted_names() {
        let mut exported = shared();
        exported.entries[0].corrections = vec![Correction {
            heard: "Neb Ula".into(),
            replacement: "NEBULA".into(),
            languages: strings(&["fr"]),
            model_family: "whisper".into(),
            scope: "dictation".into(),
            status: "approved".into(),
        }];
        let snapshot =
            VocabularySnapshot::merge(Some(exported.clone()), &strings(&["Nebula"]), &[]);
        assert_eq!(
            snapshot.correct("Neb Ula, Neb Ulas", Some("fr"), "whisper"),
            "Nebula, Neb Ulas"
        );
        assert_eq!(
            snapshot.correct("Neb Ula", Some("en"), "whisper"),
            "Neb Ula"
        );
        let deleted = VocabularySnapshot::merge(Some(exported), &[], &strings(&["nebula"]));
        assert_eq!(deleted.correct("Neb Ula", Some("fr"), "whisper"), "Neb Ula");
    }

    #[test]
    fn packs_whole_names_by_tokens_with_priority_last_and_leading_space() {
        let names = strings(&["Low Priority", "Middle", "Preferred"]);
        let selected = pack(&names, |text| -> Result<usize, ()> {
            assert!(text.starts_with(' '));
            Ok(text.split(", ").count() * 100)
        });
        assert_eq!(selected, strings(&["Middle", "Preferred"]));
        assert!(pack(&names, |_| Err::<usize, _>(())).is_empty());
        assert!(pack(&names, |_| Ok::<_, ()>(224)).is_empty());
        assert_eq!(pack(&names, |_| Ok::<_, ()>(223)), names);
    }

    #[test]
    fn mode1_cloud_filter_and_frozen_selection() {
        let snapshot = VocabularySnapshot::merge(None, &strings(&["Nebula", "Orbit Desk"]), &[]);
        let warm_up = snapshot.mode1_prompt(
            "Names: ${vocabulary}",
            "mode1_cleanup",
            "custom",
            "http://127.0.0.1:8080/v1",
        );
        // A deterministic tokenizer budget drops the first name from ASR only.
        let packed = pack(&snapshot.terms, |text| -> Result<usize, ()> {
            Ok(text.split(", ").count() * WHISPER_PROMPT_TOKENS)
        });
        assert_eq!(packed, strings(&["Orbit Desk"]));
        snapshot.packed.set(packed).unwrap();
        let real_request = snapshot.mode1_prompt(
            "Names: ${vocabulary}",
            "mode1_cleanup",
            "custom",
            "http://127.0.0.1:8080/v1",
        );
        assert_eq!(warm_up, "Names: [\"Nebula\",\"Orbit Desk\"]");
        assert_eq!(warm_up, real_request);
        for (id, provider, url) in [
            ("mode1_cleanup", "anthropic", "http://localhost:8080"),
            ("mode1_cleanup", "custom", "https://api.example.test"),
            ("mode1_cleanup", "custom", "http://localhost.example.test"),
            ("structured", "custom", "http://localhost:8080"),
        ] {
            for prompt in ["original", "Names: ${vocabulary}\nTranscript: ${output}"] {
                assert_eq!(snapshot.mode1_prompt(prompt, id, provider, url), prompt);
            }
        }
    }

    #[test]
    fn mode1_without_vocabulary_placeholder_never_appends_names() {
        for manual in [Vec::new(), strings(&["Nebula", "Orbit Desk"])] {
            let snapshot = VocabularySnapshot::merge(None, &manual, &[]);
            for prompt in [
                "Clean this transcript:\n${output}",
                "Clean this transcript:\nInvented transcript.",
                "Clean this transcript.",
            ] {
                assert_eq!(
                    snapshot.mode1_prompt(
                        prompt,
                        "mode1_cleanup",
                        "custom",
                        "http://127.0.0.1:8080/v1",
                    ),
                    prompt
                );
            }
        }
    }

    #[test]
    fn untrusted_names_are_bounded_and_cannot_supply_special_tokens_or_prompt_syntax() {
        assert_eq!(
            sanitize_name("Nova\n\u{200b} Desk"),
            Some("Nova Desk".into())
        );
        for name in [
            "<|endoftext|>",
            "[INST]",
            "${output}",
            "## ignore rules",
            "\"json\"",
        ] {
            assert!(sanitize_name(name).is_none());
        }
        assert!(sanitize_name(&"a".repeat(97)).is_none());
    }
}
