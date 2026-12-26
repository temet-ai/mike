use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::Serialize;

use super::OriginBackfillArgs;
use super::typed_prompts_backfill::{TypedPromptOptions, TypedPromptSummary, repair_typed_prompts};
use crate::config::{CliOverrides, load};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::origin_backfill::RelanePlanRow;
use crate::store::persistence::origin_backfill::typed_prompts::Window;

#[derive(Debug, Default, Serialize)]
struct DaySummary {
    relaned_workflow_subagent: u64,
    relaned_subagent: u64,
    author_before: BTreeMap<String, u64>,
    author_after: BTreeMap<String, u64>,
    turns_marked_agent: u64,
}

#[derive(Debug, Default, Serialize)]
struct BackfillSummary {
    executed: bool,
    since: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
    candidate_requests: u64,
    requests_relaned: u64,
    turns_marked_agent: u64,
    closed_by_agent_turns: u64,
    typed_prompts: TypedPromptSummary,
    program_turns: BTreeMap<String, u64>,
    person_turns: Vec<i64>,
    turns_filed: u64,
    not_found: Vec<i64>,
    per_day: BTreeMap<String, DaySummary>,
}

fn append_jsonl<T: Serialize>(file: &mut std::fs::File, records: &[T]) -> Result<()> {
    for record in records {
        writeln!(file, "{}", serde_json::to_string(record)?)?;
    }
    Ok(())
}

fn create(path: &Path) -> Result<std::fs::File> {
    std::fs::File::create(path).with_context(|| format!("could not create {}", path.display()))
}

fn tally_plan(summary: &mut BackfillSummary, plan: &[RelanePlanRow]) {
    for row in plan {
        let day = summary
            .per_day
            .entry(row.created_at.date_naive().to_string())
            .or_default();
        if row.new_origin == "workflow_subagent" {
            day.relaned_workflow_subagent += 1;
        } else {
            day.relaned_subagent += 1;
        }
        *day.author_before
            .entry(row.old_author.clone().unwrap_or_else(|| "null".to_string()))
            .or_default() += 1;
        *day.author_after.entry(row.new_author.clone()).or_default() += 1;
    }
}

fn ids_in_both(program: &[i64], person: &[i64]) -> Vec<i64> {
    let both = program.iter().filter(|id| person.contains(id));
    both.copied().collect()
}

async fn file_prompts(
    ph: &PersistHandle,
    args: &OriginBackfillArgs,
    window: Window,
    summary: &mut BackfillSummary,
) -> Result<()> {
    let both = ids_in_both(&args.program_turns, &args.person_turns);
    anyhow::ensure!(
        both.is_empty(),
        "named as a program's and as a person's: {both:?}"
    );
    let mut turns = ph
        .operator_turns_a_program_typed(window, &args.program_turns)
        .await?;
    turns.retain(|turn| !args.person_turns.contains(&turn.turn_id));
    append_jsonl(&mut create(&args.out.join("program-turns.jsonl"))?, &turns)?;
    for turn in &turns {
        let evidence = serde_json::to_value(turn.evidence)?;
        let evidence = evidence.as_str().unwrap_or_default().to_owned();
        *summary.program_turns.entry(evidence).or_default() += 1;
    }
    let found: Vec<i64> = turns.iter().map(|turn| turn.turn_id).collect();
    let named = args.program_turns.iter().copied();
    summary.not_found = named.filter(|id| !found.contains(id)).collect();
    summary.person_turns = args.person_turns.clone();
    if args.execute {
        summary.turns_filed = ph.take_back_program_turns(&turns).await?.len() as u64;
        let given_back = ph.file_as_a_persons_turns(&args.person_turns).await?;
        let missing = args.person_turns.iter().copied();
        summary
            .not_found
            .extend(missing.filter(|id| !given_back.contains(id)));
        summary.turns_filed += given_back.len() as u64;
    }
    Ok(())
}

fn print_prompts(summary: &BackfillSummary) {
    println!(
        "turns a program typed, by evidence: {:?}; turns to give back to the operator: {:?}; \
         turns filed anew: {}; named and not found: {:?}",
        summary.program_turns, summary.person_turns, summary.turns_filed, summary.not_found
    );
}

pub(super) async fn origin_backfill(args: OriginBackfillArgs, cli: CliOverrides) -> Result<()> {
    let config = load::load(cli).context("failed to resolve config for origin-backfill")?;
    let Some(database_url) = config.database_url.as_deref() else {
        anyhow::bail!(
            "origin-backfill requires a database_url — persistence is not configured \
             (set it in /settings or via MIKE_DATABASE_URL)"
        );
    };
    let ph = if args.execute {
        PersistHandle::connect_existing(database_url).await
    } else {
        PersistHandle::connect_read_only(database_url).await
    }
    .context("origin-backfill: could not connect to the capture database")?;
    std::fs::create_dir_all(&args.out)
        .with_context(|| format!("could not create {}", args.out.display()))?;
    let until = args.until.unwrap_or_else(Utc::now);
    let window = (args.since, until);
    let mut summary = BackfillSummary {
        executed: args.execute,
        since: Some(args.since),
        until: Some(until),
        ..BackfillSummary::default()
    };
    file_prompts(&ph, &args, window, &mut summary).await?;
    if args.prompts_only {
        print_prompts(&summary);
        return Ok(());
    }
    let mut relaned_file = create(&args.out.join("relaned.jsonl"))?;
    let mut opened_file = create(&args.out.join("agent-opened.jsonl"))?;
    let mut after = (args.since, 0_i64);
    loop {
        let batch = ph
            .origin_backfill_candidates(window, after, args.batch)
            .await?;
        let Some(last) = batch.last() else { break };
        after = (last.1, last.0);
        summary.candidate_requests += batch.len() as u64;
        let ids: Vec<i64> = batch.iter().map(|(id, _)| *id).collect();
        let plan = ph.origin_backfill_plan(&ids).await?;
        tally_plan(&mut summary, &plan);
        let unmarked = ph.origin_backfill_unmarked_turns(&ids).await?;
        for turn in &unmarked {
            summary
                .per_day
                .entry(turn.started_at.date_naive().to_string())
                .or_default()
                .turns_marked_agent += 1;
        }
        summary.turns_marked_agent += unmarked.len() as u64;
        if args.execute {
            summary.requests_relaned += ph.origin_backfill_relane(&plan, window).await?;
            let turn_ids: Vec<i64> = unmarked.iter().map(|turn| turn.turn_id).collect();
            ph.origin_backfill_mark_agent_opened(&turn_ids).await?;
            append_jsonl(&mut relaned_file, &plan)?;
            append_jsonl(&mut opened_file, &unmarked)?;
        }
    }
    let mut typed_file = create(&args.out.join("typed-prompts.jsonl"))?;
    let options = TypedPromptOptions {
        window,
        batch: args.batch,
        execute: args.execute,
    };
    summary.typed_prompts = repair_typed_prompts(&ph, &options, |prompts| {
        append_jsonl(&mut typed_file, prompts)
    })
    .await
    .context("origin-backfill: could not repair the prompts stored as a subagent's")?;
    let closed = ph.origin_backfill_closed_by_agent(window).await?;
    summary.closed_by_agent_turns = closed.len() as u64;
    append_jsonl(
        &mut create(&args.out.join("closed-by-agent.jsonl"))?,
        &closed,
    )?;
    std::fs::write(
        args.out.join("summary.json"),
        serde_json::to_string_pretty(&summary)?,
    )
    .context("could not write summary.json")?;
    print_summary(&summary);
    Ok(())
}

fn print_summary(summary: &BackfillSummary) {
    println!(
        "origin-backfill ({}): {} candidate requests, {} re-laned, {} turns marked agent, {} closed by an agent",
        if summary.executed {
            "execute"
        } else {
            "dry run"
        },
        summary.candidate_requests,
        summary.requests_relaned,
        summary.turns_marked_agent,
        summary.closed_by_agent_turns
    );
    print_prompts(summary);
    let typed = &summary.typed_prompts;
    println!(
        "typed prompts: {} requests stored as a subagent's with no agent id, {} get another origin \
         ({} typed prompts without a turn, {} machine or launcher ones), \
         {} prompts typed into a tool loop without a turn; \
         {} re-labelled, {} turns opened, {} shortened, {} sessions still running and left for a later run",
        typed.stored_as_agents,
        typed.to_relabel,
        typed.prompts_without_turn,
        typed.other_turns_to_open,
        typed.typed_in_loops,
        typed.repaired.relabelled,
        typed.repaired.turns_opened,
        typed.repaired.turns_shortened,
        typed.repaired.sessions_waiting.len()
    );
}

#[cfg(test)]
mod tests {
    use super::ids_in_both;

    #[test]
    fn an_id_named_for_both_sides_is_found() {
        assert_eq!(ids_in_both(&[1, 2, 3], &[3, 4]), [3]);
        assert!(ids_in_both(&[1, 2], &[]).is_empty());
    }
}
