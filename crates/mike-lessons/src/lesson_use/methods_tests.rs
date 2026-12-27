use super::super::cuts_tests_support::{Verdict, example};
use super::*;

fn case(prompt: i64, item: i64, verdict: Verdict, chars: u32) -> Example {
    let mut row = example(item, verdict, 1.0);
    (row.session_id, row.request_id) = (prompt, prompt);
    row.inputs.chars = chars;
    row
}

fn rows_of(rows: &[Example], score: impl Fn(&Example) -> f64) -> Vec<Row<'_>> {
    rows.iter()
        .map(|example| Row {
            example,
            this: score(example),
            fitted: 0.0,
        })
        .collect()
}

#[test]
fn a_budget_is_spent_in_each_prompt_by_text_and_not_over_all_prompts_at_once() {
    let rows = [
        case(1, 1, Verdict::Used, 100),
        case(1, 2, Verdict::NotApplicable, 100),
        case(2, 3, Verdict::Used, 100),
        case(2, 4, Verdict::NotApplicable, 100),
    ];
    let all_of_one_prompt_first = |row: &Example| match row.item_id {
        1 => 0.9,
        2 => 0.8,
        3 => 0.2,
        _ => 0.1,
    };
    let kept = kept(
        &rows_of(&rows, all_of_one_prompt_first),
        0.5,
        THAT_WERE_USED,
    );
    assert_eq!(kept, Some(1.0), "each prompt has room for its best one");

    let long = [
        case(1, 1, Verdict::Used, 300),
        case(1, 2, Verdict::NotApplicable, 100),
    ];
    let kept = super::kept(
        &rows_of(&long, |row| -(row.item_id as f64)),
        0.5,
        THAT_WERE_USED,
    );
    let wanted = 200.0 / 300.0;
    assert!(
        kept.is_some_and(|kept| (kept - wanted).abs() < 1e-9),
        "{kept:?}"
    );
}

#[test]
fn the_combined_method_ranks_within_a_prompt_by_the_situation_and_earlier_use() {
    let mut rows = [
        case(1, 1, Verdict::Used, 100),
        case(1, 2, Verdict::Used, 100),
        case(2, 3, Verdict::Used, 100),
    ];
    for row in &mut rows {
        row.inputs.record.judged = 10;
        row.inputs.record.told = 10;
        row.inputs.record.applicable = 10;
    }
    rows[0].inputs.record.used = 9;
    rows[1].inputs.record.used = 1;
    let ranked = mean_rank(&rows);
    assert!(ranked[0] > ranked[1], "both applied as often: {ranked:?}");
    assert_eq!(ranked[2], Some(1.0), "alone in its prompt it is the best");
}
