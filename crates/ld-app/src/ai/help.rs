//! The guide in `docs/AI-GUIDE.md`, one part at a time, and the operations'
//! own descriptions.

use super::catalog::{Args, OPS};
use super::{Answer, Failure};
use serde_json::{Value, json};

const GUIDE: &str = include_str!("../../../../docs/AI-GUIDE.md");

/// A part of the guide: its heading and its text.
struct Topic {
    title: &'static str,
    /// Under a heading with more than one part, such as Recipes.
    inner: bool,
    text: &'static str,
}

fn topics() -> Vec<Topic> {
    let mut starts: Vec<(usize, bool)> = Vec::new();
    let mut at = 0;
    for line in GUIDE.split_inclusive('\n') {
        if line.starts_with("## ") || line.starts_with("### ") {
            starts.push((at, line.starts_with("### ")));
        }
        at += line.len();
    }
    starts
        .iter()
        .enumerate()
        .map(|(i, &(from, inner))| {
            let to = starts.get(i + 1).map_or(GUIDE.len(), |s| s.0);
            let text = GUIDE[from..to].trim_end();
            Topic { title: text.lines().next().unwrap_or_default().trim_start_matches('#').trim(), inner, text }
        })
        .collect()
}

/// How well `wanted` fits a title: the number of its words that are in it.
fn fit(title: &str, wanted: &str) -> usize {
    let title = title.to_lowercase();
    if title == wanted {
        return usize::MAX;
    }
    wanted.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 2 && title.contains(w)).count()
}

/// Text answers are given as they are, not as JSON.
pub fn guide(args: &Args) -> Answer {
    let all = topics();
    let names: Vec<&str> = all.iter().map(|t| t.title).collect();
    let Some(wanted) = args.text("topic").map(str::to_lowercase) else {
        let opening: Vec<&str> = all.iter().take_while(|t| t.title != "Recipes").map(|t| t.text).collect();
        let rest: Vec<String> = all.iter().skip(opening.len()).filter(|t| t.title != "Recipes").map(|t| format!("- {}", t.title)).collect();
        let list = format!("## Topics\n\nAsk for one of these with help.guide and its topic:\n\n{}", rest.join("\n"));
        return Ok(Value::String(format!("{}\n\n{list}", opening.join("\n\n"))));
    };
    let best = all.iter().map(|t| fit(t.title, &wanted)).max().filter(|b| *b > 0);
    let Some(best) = best else {
        return Err(Failure::new("not_found", format!("The guide has no topic like {wanted:?}. It has: {}.", names.join("; "))));
    };
    let parts: Vec<&str> = all
        .iter()
        .enumerate()
        .filter(|(_, t)| fit(t.title, &wanted) == best)
        .flat_map(|(i, t)| {
            // A heading brings the parts under it.
            let under = if t.inner { 0 } else { all[i + 1..].iter().take_while(|n| n.inner).count() };
            all[i..=i + under].iter().map(|t| t.text)
        })
        .collect();
    Ok(Value::String(parts.join("\n\n")))
}

pub fn operation(args: &Args) -> Answer {
    let wanted = args.text("name").unwrap_or_default().to_lowercase();
    let exact: Vec<Value> = OPS.iter().filter(|o| o.name == wanted).map(|o| o.to_json()).collect();
    let found = if exact.is_empty() {
        OPS.iter().filter(|o| o.name.contains(&wanted)).map(|o| o.to_json()).collect()
    } else {
        exact
    };
    if found.is_empty() {
        let names: Vec<&str> = OPS.iter().map(|o| o.name).collect();
        return Err(Failure::new("not_found", format!("No operation is called like {wanted:?}. There are: {}.", names.join(", "))));
    }
    Ok(json!({ "operations": found }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::catalog;

    fn ask(topic: Option<&str>) -> Answer {
        let request = topic.map_or_else(|| json!({}), |t| json!({ "topic": t }));
        guide(&catalog::find("help.guide").unwrap().check(request.as_object().unwrap()).unwrap())
    }

    #[test]
    fn the_guide_opens_with_the_rules_and_lists_its_topics() {
        let Ok(Value::String(text)) = ask(None) else { panic!() };
        assert!(text.contains("You cannot hear"));
        assert!(text.contains("- Make a practice loop of a song"));
        assert!(text.len() < 8_000, "short enough to read first: {}", text.len());
    }

    #[test]
    fn a_topic_is_found_by_its_words() {
        let Ok(Value::String(text)) = ask(Some("practice loop")) else { panic!() };
        assert!(text.starts_with("### Make a practice loop of a song"), "{text}");
        assert!(!text.contains("\n### "), "only that one");
        assert_eq!(ask(Some("zither")).unwrap_err().code, "not_found");
    }

    /// Words such as `song.set_loop` in the guide.
    fn named(text: &str) -> Vec<&str> {
        let groups = ["help", "app", "project", "file", "export", "history", "song", "marker", "loop"];
        text.split('`')
            .skip(1)
            .step_by(2)
            .filter(|t| t.split_once('.').is_some_and(|(a, b)| groups.contains(&a) && !b.is_empty() && b.chars().all(|c| c.is_ascii_lowercase() || c == '_')))
            .collect()
    }

    #[test]
    fn the_guide_promises_only_what_there_is() {
        let used = named(GUIDE);
        assert!(used.len() > 15, "{used:?}");
        for name in used {
            assert!(catalog::find(name).is_some(), "the guide names {name}, which does not exist");
        }
        for (code, _) in catalog::COMMON_ERRORS {
            assert!(GUIDE.contains(&format!("`{code}`")), "the guide does not say what to do about {code}");
        }
    }

    #[test]
    fn the_list_of_operations_says_which_ones_work() {
        const LIST: &str = include_str!("../../../../docs/AI-OPERATIONS.md");
        // Phase 1, and the part of phase 2 that is built.
        let works = |l: &str| l.trim_end().ends_with("| 1 |") || l.trim_end().ends_with("| 2, built |") || l.trim_end().ends_with("| 3, built |");
        for row in LIST.lines().filter(|l| l.starts_with("| `") && works(l)) {
            for name in named(row.split('|').nth(1).unwrap()) {
                assert!(catalog::find(name).is_some(), "{name} is listed as working");
            }
        }
        for op in OPS {
            assert!(LIST.lines().any(|l| l.contains(&format!("`{}`", op.name)) && works(l)), "{} is not listed", op.name);
        }
    }
}
