use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Utc};
use mike_lessons::lesson_cache::InjectableLesson;
use mike_lessons::lesson_cache::relevance::LessonRelevance;
use mike_lessons::store::persistence::PersistHandle;

use super::data::{self, Lesson, Pair, Supply, Turn};
use super::matcher::picked;

type Window = (DateTime<Utc>, DateTime<Utc>);

struct Nearest<'a> {
    pair: Pair,
    correction: &'a str,
    text: &'a str,
}

fn nearest<'a>(turn: &'a Turn, lessons: &'a [Lesson]) -> Option<Nearest<'a>> {
    let correction = turn.correction.as_deref()?;
    let pool: Vec<&InjectableLesson> = lessons
        .iter()
        .filter(|lesson| lesson.could_cover(turn))
        .map(|lesson| &lesson.injectable)
        .collect();
    let words = LessonRelevance::default();
    let id = *picked(&words, &pool, &turn.session, correction, 1).first()?;
    let lesson = pool.iter().find(|lesson| lesson.id == id)?;
    Some(Nearest {
        pair: Pair {
            turn: turn.id,
            lesson: id,
            confirmed: None,
            mistake: None,
        },
        correction,
        text: &lesson.text,
    })
}

pub async fn print_candidates(
    persist: &PersistHandle,
    window: Window,
    checked: &[Pair],
    show: bool,
) -> anyhow::Result<()> {
    let turns = data::turns_between(persist, window, None).await?;
    let lessons = data::lessons(persist, &[], "").await?;
    let judged = judged(checked);
    let mut found = 0;
    for near in turns
        .iter()
        .filter(|turn| !judged.contains(&turn.id))
        .filter_map(|turn| nearest(turn, &lessons))
    {
        found += 1;
        println!("{}", serde_json::to_string(&near.pair)?);
        if show {
            eprintln!(
                "  correction: {}\n  lesson:     {}\n",
                near.correction, near.text
            );
        }
    }
    eprintln!(
        "{} corrected turns; {found} not checked yet have a lesson that shares words with the correction.",
        turns.len()
    );
    Ok(())
}

pub async fn print_supplied(
    persist: &PersistHandle,
    window: Window,
    checked: &[Pair],
) -> anyhow::Result<()> {
    let turns = data::turns_between(persist, window, None).await?;
    let lessons = data::lessons(persist, &[], "").await?;
    let in_window: HashSet<i64> = turns.iter().map(|turn| turn.id).collect();
    let judged = judged(checked);
    let confirmed: Vec<Pair> = checked
        .iter()
        .filter(|pair| pair.confirmed == Some(true) && in_window.contains(&pair.turn))
        .cloned()
        .collect();
    let by_words: Vec<Pair> = turns
        .iter()
        .filter(|turn| !judged.contains(&turn.id))
        .filter_map(|turn| nearest(turn, &lessons))
        .map(|near| near.pair)
        .collect();
    println!(
        "{} corrected turns from {} to {}.\n",
        turns.len(),
        window.0.date_naive(),
        window.1.date_naive()
    );
    println!(
        "| Covering lesson | Corrections | Given with the prompt or earlier | Given during the turn |"
    );
    println!("|---|---|---|---|");
    for (name, pairs) in [
        ("confirmed by a person", &confirmed),
        ("matched by words only", &by_words),
    ] {
        let given = data::supplies(persist, pairs).await?;
        println!("{}", supplied_row(name, pairs, &given));
    }
    Ok(())
}

fn judged(checked: &[Pair]) -> HashSet<i64> {
    checked
        .iter()
        .filter(|pair| pair.confirmed.is_some())
        .map(|pair| pair.turn)
        .collect()
}

fn supplied_row(name: &str, pairs: &[Pair], given: &[Supply]) -> String {
    let mut routes: HashMap<(i64, i64), Vec<&Supply>> = HashMap::new();
    for supply in given {
        routes
            .entry((supply.turn_id, supply.lesson_id))
            .or_default()
            .push(supply);
    }
    let (early, during): (Vec<_>, Vec<_>) = routes
        .into_values()
        .partition(|supplies| supplies.iter().any(|supply| supply.with_prompt));
    format!(
        "| {name} | {} | {} | {} |",
        pairs.len(),
        by_route(&early, true),
        by_route(&during, false)
    )
}

fn by_route(turns: &[Vec<&Supply>], with_prompt: bool) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for supplies in turns {
        let routes: BTreeSet<&str> = supplies
            .iter()
            .filter(|supply| supply.with_prompt == with_prompt)
            .map(|supply| supply.route.as_str())
            .collect();
        for route in routes {
            *counts.entry(route).or_default() += 1;
        }
    }
    let split: Vec<String> = counts
        .iter()
        .map(|(route, count)| format!("{route} {count}"))
        .collect();
    match split.is_empty() {
        true => turns.len().to_string(),
        false => format!("{} ({})", turns.len(), split.join(", ")),
    }
}
