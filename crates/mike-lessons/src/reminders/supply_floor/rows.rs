use super::{Candidate, Context, apply, apply_counted, is_held};
use crate::llm::decisions::point::Decider;

pub async fn keep_rows<T: Send + Sync>(
    decider: Option<&Decider>,
    context: &Context<'_>,
    mut rows: Vec<T>,
    candidate: for<'a> fn(&'a T) -> Candidate<'a>,
) -> Vec<T> {
    let Some(decider) = decider else {
        return rows;
    };
    rows.retain(|row| !is_held(context.session, candidate(row).id));
    if rows.is_empty() {
        return rows;
    }
    let kept = {
        let asked: Vec<Candidate<'_>> = rows.iter().map(candidate).collect();
        apply(decider, context, &asked).await
    };
    rows.into_iter()
        .filter(|row| kept.contains(&candidate(row).id))
        .collect()
}

pub struct ForPrompt<T> {
    pub rows: Vec<T>,
    pub not_yet: usize,
    pub no_answer: usize,
    pub no_room: usize,
}

pub async fn keep_for_prompt<T: Send + Sync>(
    decider: Option<&Decider>,
    context: Context<'_>,
    mut rows: Vec<T>,
    candidate: for<'a> fn(&'a T) -> Candidate<'a>,
) -> ForPrompt<T> {
    let Some(decider) = decider else {
        let no_answer = rows
            .iter()
            .map(candidate)
            .filter(|asked| asked.situational && !asked.topic_line)
            .count();
        rows.retain(|row| !candidate(row).situational);
        return ForPrompt {
            no_answer,
            not_yet: 0,
            no_room: 0,
            rows,
        };
    };
    let context = Context {
        situations: true,
        ..context
    };
    let kept = {
        let asked: Vec<Candidate<'_>> = rows.iter().map(candidate).collect();
        apply_counted(decider, &context, &asked).await
    };
    rows.retain(|row| kept.ids.contains(&candidate(row).id));
    ForPrompt {
        rows,
        not_yet: kept.not_yet,
        no_answer: kept.no_answer,
        no_room: kept.no_room,
    }
}
