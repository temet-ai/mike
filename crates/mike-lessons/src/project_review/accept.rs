use chrono::Duration;
use sqlx::PgConnection;

use super::assessment::{Change, Decision, Key};
use super::decide::{Decided, Rewording, TakenOut, entry, stays_in_rules_file};
use super::evidence::Batch;
use super::prompt::{Input, Request, SYSTEM, fingerprint};
use super::withdraw::{not_withdrawn, still_said};
use crate::store::persistence::lessons::shape_apply::{
    RewrittenRule, RuleEmbedding, ShapeRewrite, Terms, also_replaces, rewrite_on,
};
use crate::store::persistence::project_review::{
    self as store, MIN_WAITING, NewVersion, ReviewClaim,
};
use crate::store::persistence::{PersistError, PersistHandle};

pub const DECIDED_BY: &str = "project_review";
const DETECTOR: &str = "project-review-v1";
const TIME_LIMIT: &str = "SET LOCAL transaction_timeout = '60s'";
const BETWEEN_REVIEWS: Duration = Duration::hours(20);
const AFTER_A_FULL_BATCH: Duration = Duration::hours(1);
const RUBRIC_CHARS: usize = 12;

pub struct Embedded {
    pub rewording: Rewording,
    pub embedding: RuleEmbedding,
}

pub struct Acceptance<'a> {
    pub claim: &'a ReviewClaim,
    pub input: &'a Input,
    pub request: &'a Request,
    pub model: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    pub version: i32,
    pub checkpoint: i64,
    pub reworded: Vec<(i64, i64)>,
    pub result: String,
}

fn read_items(input: &Input, batch: &Batch) -> Vec<i64> {
    input.material.verdicts[..batch.verdicts]
        .iter()
        .map(|v| v.item_id)
        .collect()
}

fn left_waiting(input: &Input, batch: &Batch) -> usize {
    input.material.waiting().saturating_sub(batch.verdicts)
}

fn due_in(input: &Input, batch: &Batch) -> Duration {
    let still_enough = i64::try_from(left_waiting(input, batch)).is_ok_and(|n| n >= MIN_WAITING);
    if batch.cut && still_enough {
        AFTER_A_FULL_BATCH
    } else {
        BETWEEN_REVIEWS
    }
}

pub async fn pass_over(
    db: &PersistHandle,
    claim: &ReviewClaim,
    input: &Input,
    batch: &Batch,
    through: Option<Key>,
) -> Result<bool, PersistError> {
    let mut tx = db.pool().begin().await?;
    sqlx::query(TIME_LIMIT).execute(&mut *tx).await?;
    if !claim.work.lock(&mut tx).await? {
        return Ok(false);
    }
    let through = claim.position().max(through.unwrap_or(claim.position()));
    store::follow_rewordings(&mut tx, claim.work.id).await?;
    store::close_unused_questions(&mut tx, claim.work.id, None).await?;
    let read = read_items(input, batch);
    store::drop_exceptions(&mut tx, claim.work.id, through, &read).await?;
    let result = format!("nothing to ask about {} verdicts", batch.verdicts);
    store::settle(&mut tx, &claim.work, through, Duration::zero(), &result).await?;
    tx.commit().await?;
    Ok(true)
}

impl Acceptance<'_> {
    pub async fn accept(
        &self,
        db: &PersistHandle,
        mut decided: Decided,
        embedded: Vec<Embedded>,
    ) -> Result<Option<Accepted>, PersistError> {
        let work = &self.claim.work;
        let mut tx = db.pool().begin().await?;
        sqlx::query(TIME_LIMIT).execute(&mut *tx).await?;
        if !work.lock(&mut tx).await? {
            return Ok(None);
        }
        let through = self.claim.position().max(
            self.request
                .through
                .unwrap_or_else(|| self.claim.position()),
        );
        let reworded = self.reword(&mut tx, &mut decided, embedded).await?;
        self.take_out(&mut tx, &mut decided).await?;
        self.withdraw(&mut tx, &mut decided).await?;
        let body = self.input.last.next(self.change(&decided, through));
        let read = read_items(self.input, &self.request.batch);
        let rubric: String = fingerprint(SYSTEM).chars().take(RUBRIC_CHARS).collect();
        let version = NewVersion {
            body: &body,
            read: &read,
            model: self.model,
            rubric: &rubric,
        };
        let checkpoint = store::insert_version(&mut tx, work, &version).await?;
        self.questions(&mut tx, checkpoint, &decided).await?;
        let carried = &self.request.merged.checkpoints;
        store::mark_carries_read(&mut tx, work.id, checkpoint, carried).await?;
        store::drop_exceptions(&mut tx, work.id, through, &read).await?;
        let result = self.result(body.version, &decided);
        let due = due_in(self.input, &self.request.batch);
        store::settle(&mut tx, work, through, due, &result).await?;
        tx.commit().await?;
        Ok(Some(Accepted {
            version: body.version,
            checkpoint,
            reworded,
            result,
        }))
    }

    async fn reword(
        &self,
        conn: &mut PgConnection,
        decided: &mut Decided,
        embedded: Vec<Embedded>,
    ) -> Result<Vec<(i64, i64)>, PersistError> {
        if embedded.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = embedded
            .iter()
            .flat_map(|e| e.rewording.lessons().map(|lesson| lesson.id))
            .collect();
        store::lock_lessons(&mut *conn, &ids).await?;
        let current = store::lessons(&mut *conn, &self.claim.work, &ids).await?;
        let mut reworded = Vec::new();
        for Embedded {
            rewording,
            embedding,
        } in embedded
        {
            let allowed = rewording.allowed(&current);
            let new = match allowed {
                Ok(()) => self.replace(&mut *conn, &rewording, embedding).await?,
                Err(_) => None,
            };
            if let Some(new) = new {
                reworded.extend(rewording.lessons().map(|old| (old.id, new)));
                decided.entries.extend(rewording.done(new));
            } else {
                let why = allowed
                    .err()
                    .unwrap_or_else(|| "it was changed meanwhile".to_owned());
                let kept = entry(&rewording.lesson, Decision::Keep, &rewording.evidence);
                decided.entries.push(kept);
                let other = rewording.joined.iter();
                let watched = other.map(|old| entry(old, Decision::Watch, &rewording.evidence));
                decided.entries.extend(watched);
                decided.findings.push(rewording.refused(&why));
            }
        }
        Ok(reworded)
    }

    async fn take_out(
        &self,
        conn: &mut PgConnection,
        decided: &mut Decided,
    ) -> Result<(), PersistError> {
        let wanted = std::mem::take(&mut decided.taken_out);
        if wanted.is_empty() {
            return Ok(());
        }
        let ids: Vec<i64> = wanted.iter().map(|out| out.lesson.id).collect();
        store::lock_lessons(&mut *conn, &ids).await?;
        let current = store::lessons(&mut *conn, &self.claim.work, &ids).await?;
        let mut leaving = Vec::new();
        for TakenOut { lesson, evidence } in &wanted {
            let kept = entry(lesson, Decision::Keep, evidence);
            let allowed = match current.iter().find(|now| now.id == lesson.id) {
                Some(now) if now.revision == lesson.revision => now.may_leave_rules_file(),
                _ => Err("its text changed meanwhile"),
            };
            match allowed {
                Ok(()) => {
                    leaving.push(lesson.id);
                    decided.entries.push(kept.taken_out_of_rules_file());
                }
                Err(why) => {
                    decided.entries.push(kept);
                    decided.findings.push(stays_in_rules_file(lesson.id, why));
                }
            }
        }
        store::give_only_for_prompts(conn, &leaving).await
    }

    async fn withdraw(
        &self,
        conn: &mut PgConnection,
        decided: &mut Decided,
    ) -> Result<(), PersistError> {
        let wanted = std::mem::take(&mut decided.withdrawals);
        if wanted.is_empty() {
            return Ok(());
        }
        let ids: Vec<i64> = wanted
            .iter()
            .flat_map(|w| w.lessons().map(|lesson| lesson.id))
            .collect();
        store::lock_lessons(&mut *conn, &ids).await?;
        let current = store::lessons(&mut *conn, &self.claim.work, &ids).await?;
        let mut leaving = Vec::new();
        for withdrawal in &wanted {
            let allowed = withdrawal.still_allowed(&current).unwrap_or_else(|why| {
                let refused = not_withdrawn(withdrawal.lesson.id, why);
                decided.findings.push(refused);
                Vec::new()
            });
            decided.entries.extend(withdrawal.entries(&allowed));
            leaving.extend(allowed);
        }
        store::retire_disputed(&mut *conn, &leaving).await?;
        let copies = store::copies(conn, &leaving).await?;
        for lesson in &leaving {
            let mut places: Vec<String> = copies
                .iter()
                .filter(|copy| copy.lesson_id == *lesson)
                .map(|copy| copy.place.clone())
                .collect();
            let repeats = self.input.material.repeats_of(*lesson);
            places.extend(
                repeats
                    .filter(|other| !leaving.contains(&other.id))
                    .map(|other| format!("L{}", other.id)),
            );
            if !places.is_empty() {
                decided.findings.push(still_said(*lesson, &places));
            }
        }
        decided.withdrawn = leaving.len();
        Ok(())
    }

    async fn replace(
        &self,
        conn: &mut PgConnection,
        rewording: &Rewording,
        embedding: RuleEmbedding,
    ) -> Result<Option<i64>, PersistError> {
        let rules = [RewrittenRule {
            text: rewording.text.clone(),
            embedding: Some(embedding),
        }];
        let rewrite = ShapeRewrite {
            lesson_id: rewording.lesson.id,
            rules: &rules,
            model: self.model,
            original_chars: rewording.lesson.text.chars().count(),
            rationale: &rewording.reason,
        };
        let terms = Terms {
            decided_by: DECIDED_BY,
            detector: DETECTOR,
            revision: Some(rewording.lesson.revision),
            keeps_delivery: true,
        };
        let ids = rewrite_on(&mut *conn, &rewrite, &terms).await?;
        let new = ids.and_then(|ids| ids.first().copied());
        if let (Some(new), Some(other)) = (new, &rewording.joined) {
            let second = ShapeRewrite {
                lesson_id: other.id,
                original_chars: other.text.chars().count(),
                ..rewrite
            };
            also_replaces(conn, new, &second, &terms).await?;
        }
        Ok(new)
    }

    fn change(&self, decided: &Decided, through: Key) -> Change {
        let open = self.request.questions.open + decided.opened.len();
        Change {
            position: Some(through),
            request_sha: self.request.sha(),
            lessons: decided.entries.clone(),
            standing: decided.standing.clone(),
            findings: decided.findings.clone(),
            files: self.request.files.clone(),
            questions: self.request.questions.shown.iter().map(|q| q.id).collect(),
            open_questions: i64::try_from(open.saturating_sub(decided.settled.len())).unwrap_or(0),
        }
    }

    async fn questions(
        &self,
        conn: &mut PgConnection,
        checkpoint: i64,
        decided: &Decided,
    ) -> Result<(), PersistError> {
        let work = self.claim.work.id;
        let shown: Vec<i64> = self.request.questions.shown.iter().map(|q| q.id).collect();
        store::mark_questions_shown(&mut *conn, checkpoint, &shown).await?;
        store::close_questions(&mut *conn, work, checkpoint, &decided.settled).await?;
        store::open_questions(&mut *conn, work, checkpoint, &decided.opened).await?;
        store::follow_rewordings(&mut *conn, work).await?;
        store::close_unused_questions(conn, work, Some(checkpoint)).await
    }

    fn result(&self, version: i32, decided: &Decided) -> String {
        let of = |decision| {
            decided
                .entries
                .iter()
                .filter(move |entry| entry.decision == decision)
        };
        let joined = of(Decision::Reword)
            .filter(|entry| entry.joined_with.is_some())
            .count();
        let prompt_only = of(Decision::Keep).filter(|entry| entry.prompt_only).count();
        format!(
            "review {version} of {} verdicts, {} left: kept {}, watched {}, reworded {}, joined {}, taken out of the rules file {}, withdrawn {}, {} questions settled, {} opened, {} names dropped",
            self.request.batch.verdicts,
            left_waiting(self.input, &self.request.batch),
            of(Decision::Keep).count() - prompt_only,
            of(Decision::Watch)
                .count()
                .saturating_sub(decided.withdrawn),
            of(Decision::Reword).count() - joined,
            joined,
            prompt_only,
            decided.withdrawn,
            decided.settled.len(),
            decided.opened.len(),
            decided.dropped
        )
    }
}
