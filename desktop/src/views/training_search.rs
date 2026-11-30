//! Finding Training modules: every word of the search must be somewhere in a module (its
//! id, titles and guides in every language, its steps' names and commands), and a step
//! that matched is named on the card.

use serde_json::Value;

use crate::views::training::{JSON_LESSON, Practice, Record};

/// What a search matched: the module itself, or one of its steps, named in the window's
/// language and with its command.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Module,
    Step {
        name: String,
        command: Option<String>,
    },
}

/// Whether every word of `query` is in `fields`, ignoring case. A blank query matches. A
/// word that only a step has makes the first such step the hit.
pub fn find(query: &str, fields: &[(Hit, String)]) -> Option<Hit> {
    let lower: Vec<(&Hit, String)> = fields
        .iter()
        .map(|(hit, text)| (hit, text.to_lowercase()))
        .collect();
    let in_module = |w: &str| {
        lower
            .iter()
            .any(|(hit, text)| **hit == Hit::Module && text.contains(w))
    };
    let mut step_words = Vec::new();
    for word in query.split_whitespace().map(str::to_lowercase) {
        if in_module(&word) {
            continue;
        }
        if !lower.iter().any(|(_, text)| text.contains(&word)) {
            return None;
        }
        step_words.push(word);
    }
    if step_words.is_empty() {
        return Some(Hit::Module);
    }
    lower
        .iter()
        .find(|(hit, text)| **hit != Hit::Module && step_words.iter().any(|w| text.contains(w)))
        .map(|(hit, _)| (*hit).clone())
}

/// What a module can be found by: its id, titles and guides in every language, and each
/// step after "start" (its names in every language, `label(key)` and its command).
pub fn fields(
    rec: &Record,
    practice: Option<&Practice>,
    lang: &str,
    label: &dyn Fn(&str) -> String,
) -> Vec<(Hit, String)> {
    let mut out = vec![(Hit::Module, rec.id.clone())];
    for (title, guide) in rec.words.values() {
        out.push((Hit::Module, title.clone()));
        out.push((Hit::Module, guide.clone()));
    }
    let steps = practice.map_or(&rec.steps[..], |p| &p.steps[..]);
    for s in steps.iter().filter(|s| s.key != "start") {
        let name = s
            .names
            .get(lang)
            .or_else(|| s.names.get("en"))
            .cloned()
            .unwrap_or_else(|| label(&s.key));
        let hit = Hit::Step {
            name,
            command: s.command.clone(),
        };
        let texts = s
            .names
            .values()
            .cloned()
            .chain([label(&s.key)])
            .chain(s.command.clone());
        out.extend(texts.map(|text| (hit.clone(), text)));
    }
    out
}

/// What the JSON lesson can be found by: its id and every word of every language.
pub fn lesson_fields(pack: &Value) -> Vec<(Hit, String)> {
    let mut out = vec![(Hit::Module, JSON_LESSON.to_string())];
    let langs = pack["translations"]
        .as_object()
        .into_iter()
        .flat_map(|t| t.values());
    for words in langs.filter_map(Value::as_object) {
        out.extend(
            words
                .values()
                .filter_map(Value::as_str)
                .map(|text| (Hit::Module, text.to_string())),
        );
    }
    out
}

/// Which step of `p` the session is at, and how many steps follow "start": None before
/// the first step and once the module is complete. "restart" is shown as "stop".
pub fn step_of(p: &Practice, stage: &str) -> Option<(usize, usize)> {
    let key = if stage == "restart" { "stop" } else { stage };
    let i = p.steps.iter().position(|s| s.key == key)?;
    (i >= 1).then(|| (i, p.steps.len() - 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::training::{Flavor, Practice, Record, Step};
    use serde_json::json;
    use std::collections::BTreeMap;

    fn step(key: &str, en: &str, command: Option<&str>) -> Step {
        Step {
            key: key.into(),
            names: BTreeMap::from([("en".to_string(), en.to_string())]),
            command: command.map(str::to_string),
            ui: None,
        }
    }

    fn recovery() -> Record {
        Record {
            id: "web-service-recovery".into(),
            completed: false,
            words: BTreeMap::from([
                (
                    "en".to_string(),
                    (
                        "Podbag Training · Recover a web server with logs".to_string(),
                        "Find why a server stops.".to_string(),
                    ),
                ),
                (
                    "ko".to_string(),
                    (
                        "Podbag Training · 로그로 웹 서버 장애 해결하기".to_string(),
                        "서버가 멈춘 이유를 찾습니다.".to_string(),
                    ),
                ),
            ]),
            steps: vec![
                step(
                    "runFailed",
                    "Run the server with a missing setting",
                    Some("podbag run -d --name lab-web sh -c 'echo \"SITE_TITLE is required\"'"),
                ),
                step(
                    "readRecoveryLogs",
                    "Read the startup error in the CLI",
                    Some("podbag logs lab-web"),
                ),
            ],
        }
    }

    fn found(query: &str) -> Option<Hit> {
        let rec = recovery();
        let practice = crate::views::training::practice_for(&rec);
        find(
            query,
            &fields(&rec, practice.as_ref(), "en", &|k| k.to_string()),
        )
    }

    #[test]
    fn finds_a_module_by_id() {
        assert_eq!(found("web-service-recovery"), Some(Hit::Module));
    }

    #[test]
    fn finds_a_title_in_another_language() {
        assert_eq!(found("장애"), Some(Hit::Module));
    }

    #[test]
    fn finds_a_step_command_and_names_the_step() {
        match found("SITE_TITLE") {
            Some(Hit::Step { name, command }) => {
                assert_eq!(name, "Run the server with a missing setting");
                assert!(command.unwrap().contains("SITE_TITLE"));
            }
            other => panic!("not a step: {other:?}"),
        }
    }

    #[test]
    fn every_word_must_match() {
        assert_eq!(found("logs nginx"), None);
        assert!(found("lab-web logs").is_some());
    }

    #[test]
    fn case_does_not_matter() {
        assert_eq!(found("RECOVER"), Some(Hit::Module));
    }

    #[test]
    fn blank_query_matches_everything() {
        assert_eq!(find("   ", &[]), Some(Hit::Module));
    }

    #[test]
    fn the_lesson_matches_its_words() {
        let words = lesson_fields(&json!({
            "translations": { "en": { "title": "Lab 1 · My HTTP API" } }
        }));
        assert_eq!(find("http api", &words), Some(Hit::Module));
        assert_eq!(find("volume-api", &words), Some(Hit::Module));
    }

    #[test]
    fn steps_count_from_the_first_after_start() {
        let lab = |k: &str| step(k, k, None);
        let p = Practice {
            id: "m".into(),
            namespace: "training.course.",
            steps: vec![lab("start"), lab("a"), lab("stop"), lab("c")],
            flavor: Flavor::Course,
        };
        assert_eq!(step_of(&p, "stop"), Some((2, 3)));
        assert_eq!(step_of(&p, "restart"), Some((2, 3)));
        assert_eq!(step_of(&p, "start"), None);
        assert_eq!(step_of(&p, "complete"), None);
    }
}
