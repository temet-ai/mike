use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use uuid::Uuid;

use super::judge_jev::{jev_judge, keep_what_the_receipts_said, refuted};
use super::proofs;
use super::task_diff;
use super::{
    CriterionText, EarlierVerdict, JudgeAnswer, JudgeInput, JudgeVerdict, LeafError, LeafModel,
    ReportFacts, SharedTask, judge, verdict_events,
};
use crate::launch::fleet::acceptance_register::register;
use crate::launch::fleet::definition::FleetDefinition;
use crate::launch::fleet::events::{EventKind, FleetEvent};
use crate::launch::fleet::floor::Outcome;
use crate::launch::fleet::idle::call_the_fleet_tick;
use crate::launch::fleet::problems::{self, Trigger};
use crate::launch::fleet::report::Exercised;
use crate::launch::fleet::status::note_facts;
use crate::llm::decisions::point::Decider;
use crate::llm::decisions::record::DecisionSubject;
use crate::store::persistence::PersistHandle;

#[derive(Debug, Clone)]
pub struct ReportToJudge {
    pub run: String,
    pub fleet: String,
    pub task: String,
    pub seat: Uuid,
    pub note: Uuid,
    pub sha: String,
    pub criteria: Vec<String>,
    pub exercised: Option<Exercised>,
    pub tests_changed: Vec<String>,
    pub unestablished: Vec<String>,
}

pub const FAILS_BEFORE_A_PROBLEM: usize = 3;
const EXERCISE: &str = "exercise";

#[cfg(any(test, feature = "test-seams"))]
pub async fn judge_report(
    model: &dyn LeafModel,
    persist: &PersistHandle,
    def: &FleetDefinition,
    report: &ReportToJudge,
    floor: Outcome,
) -> Result<(), LeafError> {
    judge_report_with(None, model, persist, def, (report, floor)).await
}

pub async fn judge_report_with(
    decider: Option<&Decider>,
    model: &dyn LeafModel,
    persist: &PersistHandle,
    def: &FleetDefinition,
    (report, floor): (&ReportToJudge, Outcome),
) -> Result<(), LeafError> {
    let events = persist
        .fleet()
        .fleet_events_since(&report.run, 0)
        .await
        .unwrap_or_default();
    let earlier = earlier_rounds(&events, &report.task);
    let commits = task_diff::commits_of(&events, &report.task, &report.sha);
    let mut input = input_for(persist, def, report, (floor, &commits), earlier.clone()).await;
    prove(persist, report, &mut input, &events).await;
    let answer = match refuted(&input).filter(|_| input.floor.reaches_judge()) {
        Some(answer) => {
            if let Some(decider) = decider {
                let subject = subject_of(persist, report).await;
                keep_what_the_receipts_said(decider, &input, subject).await;
            }
            answer
        }
        None => judged_by_model(decider, model, persist, (report, &input)).await?,
    };
    record(persist, report, &answer).await;
    open_problem_on_repeated_fails(persist, report, &answer, &earlier).await;
    Ok(())
}

async fn judged_by_model(
    decider: Option<&Decider>,
    model: &dyn LeafModel,
    persist: &PersistHandle,
    (report, input): (&ReportToJudge, &JudgeInput),
) -> Result<JudgeAnswer, LeafError> {
    let by_jev = match decider {
        Some(decider) => jev_judge(decider, input, subject_of(persist, report).await).await,
        None => None,
    };
    let judged = match by_jev {
        Some(judged) => judged,
        None => judge(model, input).await?,
    };
    Ok(proofs::held_to(judged.answer, &input.proofs))
}

async fn subject_of(persist: &PersistHandle, report: &ReportToJudge) -> DecisionSubject {
    let session_id = persist
        .resolve_session_db_id(&report.seat.to_string())
        .await
        .ok()
        .flatten();
    let fleet = persist
        .fleet()
        .find_fleet_for_session(report.seat)
        .await
        .ok()
        .flatten();
    DecisionSubject {
        session_id,
        fleet_run_id: fleet.map(|row| row.id),
        commit_sha: Some(report.sha.clone()),
        message_uuid: Some(report.note),
        ..DecisionSubject::default()
    }
}

async fn prove(
    persist: &PersistHandle,
    report: &ReportToJudge,
    input: &mut JudgeInput,
    events: &[FleetEvent],
) {
    let mut asked = input.criteria.clone();
    asked.push(CriterionText {
        id: EXERCISE.to_owned(),
        text: String::new(),
        check: format!("`{}`", input.report.exercised_command.replace('`', "")),
    });
    let landed = proofs::landed_at(events, &report.sha);
    let at = (report.sha.as_str(), landed, input.diffs.as_slice());
    let (exercise, named) = proofs::collect(persist, &report.run, &asked, at)
        .await
        .into_iter()
        .partition(|proof: &proofs::Proof| proof.criterion == EXERCISE);
    let exercise: Vec<proofs::Proof> = exercise;
    input.exercised = exercise.first().map(|proof| proof.standing);
    input.proofs = named;
}

pub fn earlier_rounds(events: &[FleetEvent], task: &str) -> Vec<EarlierVerdict> {
    let mut by_note: Vec<(Uuid, EarlierVerdict)> = Vec::new();
    let mut ordered: Vec<&FleetEvent> = events
        .iter()
        .filter(|e| e.kind == EventKind::VerdictRecorded && e.task.as_deref() == Some(task))
        .collect();
    ordered.sort_by_key(|e| (e.occurred_at, e.id));
    for event in ordered {
        let Some(note) = event
            .payload
            .get("note_uuid")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<Uuid>().ok())
        else {
            continue;
        };
        let passed = event.payload.get("passed").and_then(|v| v.as_bool()) == Some(true);
        let criterion = event
            .payload
            .get("criterion")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let needed = event
            .payload
            .get("needed")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        match by_note.iter_mut().find(|(known, _)| *known == note) {
            Some((_, verdict)) => {
                verdict.passed &= passed;
                verdict.criteria.push(criterion);
                if verdict.needed.is_empty() {
                    verdict.needed = needed;
                }
            }
            None => by_note.push((
                note,
                EarlierVerdict {
                    round: by_note.len() + 1,
                    passed,
                    criteria: vec![criterion],
                    needed,
                },
            )),
        }
    }
    by_note.into_iter().map(|(_, verdict)| verdict).collect()
}

pub fn repeatedly_failed(answer: &JudgeAnswer, earlier: &[EarlierVerdict]) -> Vec<String> {
    if answer.verdict != JudgeVerdict::Fail {
        return Vec::new();
    }
    answer
        .criteria
        .iter()
        .filter(|criterion| {
            let before = earlier
                .iter()
                .filter(|v| !v.passed && v.criteria.contains(criterion))
                .count();
            before + 1 >= FAILS_BEFORE_A_PROBLEM
        })
        .cloned()
        .collect()
}

async fn open_problem_on_repeated_fails(
    persist: &PersistHandle,
    report: &ReportToJudge,
    answer: &JudgeAnswer,
    earlier: &[EarlierVerdict],
) {
    let failed = repeatedly_failed(answer, earlier);
    if failed.is_empty() {
        return;
    }
    let needed: Vec<&str> = earlier
        .iter()
        .filter(|v| !v.passed)
        .map(|v| v.needed.as_str())
        .chain(answer.needed.as_deref())
        .filter(|n| !n.trim().is_empty())
        .collect();
    let detail = format!(
        "task {} has failed {} on {} rounds; what each round needed: {}",
        report.task,
        failed.join(", "),
        earlier.iter().filter(|v| !v.passed).count() + 1,
        needed.join(" | ")
    );
    if let Err(err) = problems::open(
        persist,
        &report.run,
        Trigger::CriterionFailedThrice,
        Some(&report.task),
        &detail,
    )
    .await
    {
        tracing::warn!(error = %err, task = %report.task, "fleet judge: could not open the repeated-fail problem");
    }
}

async fn record(persist: &PersistHandle, report: &ReportToJudge, answer: &JudgeAnswer) {
    for event in verdict_events(&report.run, &report.task, None, report.note, answer) {
        if let Err(err) = persist.fleet().append_fleet_event(&event).await {
            tracing::warn!(error = %err, task = %report.task, "fleet judge: could not record a verdict");
        }
    }
    call_the_fleet_tick();
    if answer.verdict != JudgeVerdict::Pass {
        tell_seat(persist, report.seat, &verdict_mail(report, answer)).await;
    }
}

pub async fn tell_seat(persist: &PersistHandle, seat: Uuid, body: &str) {
    if let Err(err) = persist
        .launch()
        .insert_message(Uuid::new_v4(), seat, None, body)
        .await
    {
        tracing::warn!(error = %err, %seat, "fleet judge: could not mail the seat");
    }
}

fn verdict_mail(report: &ReportToJudge, answer: &JudgeAnswer) -> String {
    let short = report.sha.get(..10).unwrap_or(&report.sha);
    let mut text = format!(
        "[mike judge] FAIL task {} {} at {short}: {}",
        report.task,
        answer.criteria.join(", "),
        answer.observation.trim()
    );
    if let Some(needed) = answer
        .needed
        .as_deref()
        .map(str::trim)
        .filter(|needed| !needed.is_empty())
    {
        text.push_str("\nNeeded before a pass: ");
        text.push_str(needed);
    }
    if !answer.evidence_read.is_empty() {
        text.push_str("\nEvidence read: ");
        text.push_str(&answer.evidence_read.join(", "));
    }
    text
}

async fn input_for(
    persist: &PersistHandle,
    def: &FleetDefinition,
    report: &ReportToJudge,
    (floor, commits): (Outcome, &[String]),
    earlier_verdicts: Vec<EarlierVerdict>,
) -> JudgeInput {
    let criteria = report
        .criteria
        .iter()
        .filter_map(|id| {
            let criterion = def.criteria.get(id)?;
            Some(CriterionText {
                id: id.clone(),
                text: criterion.text.clone(),
                check: criterion.check.clone(),
            })
        })
        .collect();
    let mut facts = facts(report);
    facts.exercised_output =
        super::check_output::exercised_output(persist, &report.run, &facts.exercised_command).await;
    facts.cited_receipts = super::check_output::cited_receipts(
        persist,
        &report.run,
        &super::check_output::cited_text(&facts.exercised_output_ref, &report.unestablished),
    )
    .await;
    let files = super::check_tests::candidate_files(&facts.exercised_command, &facts.tests_changed);
    facts.check_tests = super::check_tests::test_names(&def.repo, &report.sha, &files).await;
    JudgeInput {
        task: report.task.clone(),
        criteria,
        report: facts,
        floor,
        diffs: task_diff::patches_of(&def.repo, commits).await,
        open_obligations: open_obligations(persist, def, report).await,
        task_brief: task_brief(def, &report.task),
        shared_with: shared_with(def, &report.task, &report.criteria),
        earlier_verdicts,
        proofs: Vec::new(),
        exercised: None,
    }
}

fn task_brief(def: &FleetDefinition, task: &str) -> String {
    def.tasks
        .get(task)
        .map(|t| format!("{}: {}", t.name, t.brief))
        .unwrap_or_default()
}

fn shared_with(def: &FleetDefinition, task: &str, criteria: &[String]) -> Vec<SharedTask> {
    def.tasks
        .iter()
        .filter(|(id, _)| id.as_str() != task)
        .filter_map(|(id, other)| {
            let shared: Vec<String> = other
                .criteria
                .iter()
                .filter(|c| criteria.contains(c))
                .cloned()
                .collect();
            (!shared.is_empty()).then(|| SharedTask {
                task: id.clone(),
                name: other.name.clone(),
                criteria: shared,
            })
        })
        .collect()
}

fn facts(report: &ReportToJudge) -> ReportFacts {
    let exercised = report.exercised.clone().unwrap_or_default();
    ReportFacts {
        commit: report.sha.clone(),
        criteria: report.criteria.clone(),
        exercised_command: exercised.command,
        exercised_exit: exercised.exit,
        exercised_output_ref: exercised.output_ref,
        exercised_output: String::new(),
        check_tests: Vec::new(),
        cited_receipts: Vec::new(),
        tests_changed: report.tests_changed.clone(),
        unestablished: report.unestablished.clone(),
    }
}

async fn open_obligations(
    persist: &PersistHandle,
    def: &FleetDefinition,
    report: &ReportToJudge,
) -> Vec<String> {
    let rows = persist
        .fleet()
        .fleet_note_rows(&report.run)
        .await
        .unwrap_or_default();
    let notes: Vec<_> = rows.into_iter().map(note_facts).collect();
    register(&report.fleet, def, &notes)
        .into_iter()
        .filter(|obligation| {
            obligation.required
                && obligation.tasks.iter().any(|task| task == &report.task)
                && !obligation.accepted_for(&report.task)
        })
        .map(|obligation| {
            format!(
                "{} ({}): {}",
                obligation.obligation_id, obligation.outcome, obligation.title
            )
        })
        .collect()
}
