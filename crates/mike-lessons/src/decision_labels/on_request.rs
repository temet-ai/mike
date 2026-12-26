use std::time::Duration;

use chrono::{DateTime, Utc};

use super::second_judge::{
    AskedBy, Call, Draw, Judge, SAMPLED, Sampled, SecondPass, draw, workers_window,
};
use crate::llm::{LlmError, OpenRouterClient};
use crate::store::persistence::{PersistError, PersistHandle};

const AT_ONCE: usize = 3;
const FAILED_IN_A_ROW: usize = 3 * AT_ONCE;
const RATE_PAUSE: Duration = Duration::from_secs(10);
const RATE_PAUSES: usize = 30;

#[derive(Debug, Clone)]
pub struct Request {
    pub point: Option<String>,
    pub each: usize,
    pub from: DateTime<Utc>,
}

impl Request {
    pub fn new(point: Option<String>, each: usize, from: Option<DateTime<Utc>>) -> Self {
        Self {
            point,
            each,
            from: from.unwrap_or_else(|| workers_window(Utc::now())),
        }
    }

    fn asks_at(&self, sampled: &Sampled) -> bool {
        self.point.as_ref().is_none_or(|p| p == sampled.point)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    pub point: &'static str,
    pub to_ask: usize,
    pub stored: usize,
    pub undecided: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stopped {
    Refused(String),
    Failing(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub points: Vec<Tally>,
    pub stopped: Option<Stopped>,
}

pub type Progress<'a> = &'a mut (dyn FnMut(&Tally) + Send);

pub async fn dry_run(persist: &PersistHandle, request: &Request) -> Result<Report, PersistError> {
    let mut report = Report::default();
    for sampled in SAMPLED.iter().filter(|s| request.asks_at(s)) {
        let mut drawing = Drawing::at(persist, sampled, request);
        while let Some(calls) = drawing.next(drawing.tally.to_ask).await? {
            drawing.tally.to_ask += calls.len();
        }
        report.points.push(drawing.tally);
    }
    Ok(report)
}

pub async fn run(
    persist: &PersistHandle,
    client: &OpenRouterClient,
    request: &Request,
    progress: Progress<'_>,
) -> Result<Report, PersistError> {
    let mut asking = Asking {
        judge: Judge {
            persist,
            client,
            asked_by: AskedBy::Person,
        },
        failures: Failures::default(),
        stopped: None,
        progress,
    };
    let mut points = Vec::new();
    for sampled in SAMPLED.iter().filter(|s| request.asks_at(s)) {
        let mut drawing = Drawing::at(persist, sampled, request);
        while asking.stopped.is_none()
            && let Some(calls) = drawing.next(drawing.tally.stored).await?
        {
            asking.ask(sampled, &calls, &mut drawing.tally).await?;
        }
        points.push(drawing.tally);
    }
    Ok(Report {
        points,
        stopped: asking.stopped,
    })
}

pub(super) async fn past_the_minutes_limit<T, F>(ask: impl Fn() -> F) -> Result<T, LlmError>
where
    F: Future<Output = Result<T, LlmError>>,
{
    for _ in 0..RATE_PAUSES {
        match ask().await {
            Err(LlmError::RateLimited { .. }) => tokio::time::sleep(RATE_PAUSE).await,
            settled => return settled,
        }
    }
    ask().await
}

struct Drawing<'a> {
    persist: &'a PersistHandle,
    sampled: &'a Sampled,
    request: &'a Request,
    drawn: Vec<i64>,
    tally: Tally,
}

impl<'a> Drawing<'a> {
    fn at(persist: &'a PersistHandle, sampled: &'a Sampled, request: &'a Request) -> Self {
        Self {
            persist,
            sampled,
            request,
            drawn: Vec::new(),
            tally: Tally {
                point: sampled.point,
                ..Tally::default()
            },
        }
    }

    async fn next(&mut self, have: usize) -> Result<Option<Vec<Call>>, PersistError> {
        let missing = self.request.each.saturating_sub(have);
        let from = Draw {
            since: self.request.from,
            most: i64::try_from(missing).unwrap_or(i64::MAX),
            without: &self.drawn,
        };
        let mut calls = draw(self.persist, self.sampled, &from).await?;
        if calls.is_empty() {
            return Ok(None);
        }
        self.drawn.extend(calls.iter().map(|call| call.id));
        let drawn = calls.len();
        calls.retain(|call| call.was_decided(self.sampled));
        self.tally.undecided += drawn - calls.len();
        Ok(Some(calls))
    }
}

struct Asking<'a> {
    judge: Judge<'a>,
    failures: Failures,
    stopped: Option<Stopped>,
    progress: Progress<'a>,
}

impl Asking<'_> {
    async fn ask(
        &mut self,
        sampled: &Sampled,
        calls: &[Call],
        tally: &mut Tally,
    ) -> Result<(), PersistError> {
        for together in calls.chunks(AT_ONCE) {
            let pass = self.judge.ask_together(sampled, together).await?;
            tally.stored += pass.labelled;
            tally.failed += pass.failed;
            (self.progress)(tally);
            self.stopped = self.failures.stop_after(pass);
            if self.stopped.is_some() {
                break;
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Failures {
    in_a_row: usize,
}

impl Failures {
    fn stop_after(&mut self, pass: SecondPass) -> Option<Stopped> {
        if pass.labelled > 0 {
            self.in_a_row = 0;
        } else {
            self.in_a_row += pass.failed;
        }
        if let Some(refused) = pass.refused {
            return Some(Stopped::Refused(refused));
        }
        pass.last_failure
            .filter(|_| self.in_a_row >= FAILED_IN_A_ROW)
            .map(Stopped::Failing)
    }
}

#[cfg(test)]
#[path = "on_request_tests.rs"]
mod tests;
