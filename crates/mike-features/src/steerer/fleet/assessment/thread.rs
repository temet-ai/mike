use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

use super::conversation::Kept;
use super::fold::{Opening, Seen};
use super::reading::Portion;
use super::{Assessment, Judged, Source};
use crate::steerer::checklist_point::Criterion;
use crate::store::persistence::memory_ask_ledger::AskLedgerEntryRow;
use crate::store::persistence::scoped_work::checkpoints::NewCheckpoint;
use crate::store::persistence::scoped_work::inputs::Input;
use crate::store::persistence::steerer_repo::SteererPersist as _;
use crate::store::persistence::unread_calls::UnreadWindow;
use crate::store::persistence::{PersistError, PersistHandle};

const PORTIONS_PER_CLAIM: usize = 8;
const START_WITHIN: Duration = Duration::from_secs(90);

pub struct Thread {
    pub assessment: Assessment,
    pub kept: Option<Kept>,
    pub portion: Portion,
    pub input: Input,
    pub turn_id: Option<i64>,
    pub model: String,
    judged: (i64, DateTime<Utc>),
    read: Vec<i64>,
    started: Instant,
}

pub enum Opened {
    Covered,
    Thread(Box<Thread>),
}

fn phase_of(event: &str) -> u8 {
    match event {
        "user_prompt" => 0,
        "quiescence" => 2,
        _ => 1,
    }
}

pub fn may_start(portion: usize, elapsed: Duration) -> bool {
    portion == 0 || (portion < PORTIONS_PER_CLAIM && elapsed <= START_WITHIN)
}

impl Thread {
    pub async fn open(
        db: &PersistHandle,
        input: Input,
        request_id: i64,
        turn_id: Option<i64>,
    ) -> Result<Opened, PersistError> {
        let session_id = input.claim.session_id();
        let judged = db
            .steerer()
            .fetch_judged_request(request_id, session_id, turn_id)
            .await?
            .ok_or_else(|| {
                PersistError::DataInvariant(format!("request {request_id} is not complete"))
            })?;
        let saved = db.latest_checkpoint(input.claim.id).await?;
        let assessment = match &saved {
            Some(row) => Assessment::saved(row)?,
            None => Assessment::starting(judged.first_request, judged.first_at),
        };
        let phase = phase_of(&input.event);
        if assessment.covers(Judged { request_id, phase }) {
            return Ok(Opened::Covered);
        }
        let read = db
            .steerer()
            .fetch_read_calls(input.claim.id, assessment.seen_at, assessment.version)
            .await?;
        Ok(Opened::Thread(Box::new(Self {
            kept: saved
                .and_then(|row| row.conversation)
                .and_then(|kept| serde_json::from_value(kept).ok()),
            assessment,
            portion: Portion::default(),
            input,
            turn_id,
            model: String::new(),
            judged: (judged.id, judged.completed_at),
            read,
            started: Instant::now(),
        })))
    }

    pub fn begin(&mut self, criteria: &[Criterion], asks: &[AskLedgerEntryRow], rubric: &str) {
        let newest = asks.iter().map(|ask| ask.id).max();
        let corrected_by = asks
            .iter()
            .filter(|ask| ask.kind == "correction")
            .map(|ask| ask.id)
            .max();
        self.assessment.open(
            criteria,
            &Opening {
                input: self.input.item,
                rubric,
                corrected_by,
                newest_ask: newest,
            },
        );
    }

    pub fn may_start(&self, portion: usize) -> bool {
        may_start(portion, self.started.elapsed())
    }

    pub async fn read_next(&mut self, db: &PersistHandle) -> Result<(), PersistError> {
        let later: Vec<i64> = self.assessment.later.iter().map(|p| p.call).collect();
        let due = self.assessment.due_later(self.judged.0);
        let rows = db
            .steerer()
            .fetch_unread_calls(&UnreadWindow {
                session_id: self.input.claim.session_id(),
                judged: self.judged,
                from_request: self.assessment.from_request,
                seen_at: self.assessment.seen_at,
                read: &self.read,
                later: &later,
                due: &due,
            })
            .await?;
        self.portion = self.assessment.read(rows, self.judged);
        Ok(())
    }

    pub fn seen(&self, decision: Option<i64>, earlier_part: bool) -> Seen {
        Seen {
            input: self.input.item,
            turn_id: self.turn_id,
            request_id: self.judged.0,
            source: decision.map_or(Source::Input(self.input.item), Source::Decision),
            earlier_part,
        }
    }

    fn fitted(&mut self) -> NewCheckpoint {
        self.assessment.fit();
        let conversation = self
            .kept
            .as_ref()
            .and_then(|kept| serde_json::to_value(kept).ok());
        NewCheckpoint {
            conversation,
            ..self
                .assessment
                .to_save(&self.model, self.portion.read.clone())
        }
    }

    pub async fn save_portion(&mut self, db: &PersistHandle) -> Result<(), PersistError> {
        let new = self.fitted();
        let version = self.assessment.version;
        self.assessment.version = self.input.save_portion(db, version, &new).await?;
        self.assessment.written = None;
        self.read.append(&mut self.portion.read);
        Ok(())
    }

    pub fn finish(&mut self) -> (i32, NewCheckpoint) {
        self.assessment.turn_id = self.turn_id.or(self.assessment.turn_id);
        self.assessment.judged = Some(Judged {
            request_id: self.judged.0,
            phase: phase_of(&self.input.event),
        });
        (self.assessment.version, self.fitted())
    }
}
