use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;
use uuid::Uuid;

use super::routes::Lane;

#[derive(Debug)]
pub struct Parts {
    pub id: Uuid,
    pub(super) lane: Lane,
    spent: Mutex<Spent>,
}

#[derive(Debug, Default, Clone)]
struct Spent {
    turn: f64,
    waiting: Option<Instant>,
    asking: Option<Instant>,
    after_wake: Option<Duration>,
    asked: f64,
    read: f64,
    write: f64,
    requests: u32,
    timed: u32,
    timed_tokens: u32,
    read_tokens: i64,
    kept_tokens: i64,
    written_tokens: i64,
    remembered: usize,
    joined: Option<Uuid>,
    reader: Option<String>,
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1_000.0
}

fn tenths(value: f64) -> f64 {
    (value.max(0.0) * 10.0).round() / 10.0
}

impl Parts {
    pub fn new(id: Uuid, lane: Lane) -> Self {
        Self {
            id,
            lane,
            spent: Mutex::default(),
        }
    }

    fn change(&self, change: impl FnOnce(&mut Spent)) {
        let mut spent = self
            .spent
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        change(&mut spent);
    }

    pub fn waiting(&self) {
        self.change(|spent| spent.waiting = Some(Instant::now()));
    }

    pub fn waited(&self, time: Duration) {
        self.change(|spent| {
            spent.waiting = None;
            spent.turn += ms(time);
        });
    }

    pub fn stood_aside(&self, time: Duration) {
        self.change(|spent| spent.turn += ms(time));
    }

    pub fn joined(&self, id: Uuid) {
        self.change(|spent| spent.joined = Some(id));
    }

    pub fn answered_by(&self, reader: &str) {
        self.change(|spent| spent.reader = Some(reader.to_owned()));
    }

    pub fn reader(&self) -> Option<String> {
        let mut by = None;
        self.change(|spent| by.clone_from(&spent.reader));
        by
    }

    pub fn asking(&self) {
        self.change(|spent| spent.asking = Some(Instant::now()));
    }

    pub(super) fn after_wake(&self, elapsed: Duration) {
        self.change(|spent| spent.after_wake = Some(elapsed));
    }

    pub fn remembered(&self, questions: usize) {
        self.change(|spent| spent.remembered += questions);
    }

    pub fn asked(&self, time: Duration, reply: &Value) {
        let timing = |name: &str| reply["timings"][name].as_f64().filter(|n| *n >= 0.0);
        let count = |name: &str| reply["timings"][name].as_i64().filter(|n| *n >= 0);
        self.change(|spent| {
            spent.asking = None;
            spent.requests += 1;
            spent.asked += ms(time);
            if let (Some(read), Some(write)) = (timing("prompt_ms"), timing("predicted_ms"))
                && read + write <= ms(time)
            {
                spent.timed += 1;
                spent.read += read;
                spent.write += write;
            }
            if let (Some(read), Some(cached), Some(written)) =
                (count("prompt_n"), count("cache_n"), count("predicted_n"))
            {
                spent.timed_tokens += 1;
                spent.read_tokens = spent.read_tokens.saturating_add(read);
                spent.kept_tokens = spent.kept_tokens.saturating_add(cached);
                spent.written_tokens = spent.written_tokens.saturating_add(written);
            }
        });
    }

    pub fn adding_up_to(&self, whole: Duration) -> Value {
        let mut spent = Spent::default();
        self.change(|now| spent = now.clone());
        let open = spent.asking.map_or(0.0, |since| ms(since.elapsed()));
        let turn = spent.turn + spent.waiting.map_or(0.0, |since| ms(since.elapsed()));
        let tokens_known = spent.timed_tokens > 0;
        let mut parts = json!({
            "request_id": self.id,
            "lane": format!("{:?}", self.lane),
            "joined_request_id": spent.joined,
            "turn": tenths(turn),
            "mike": tenths(ms(whole) - turn - spent.asked - open),
            "unanswered": tenths(open),
            "between": tenths(spent.asked - spent.read - spent.write),
            "read": (spent.timed > 0).then(|| tenths(spent.read)),
            "write": (spent.timed > 0).then(|| tenths(spent.write)),
            "requests": spent.requests,
            "remembered": spent.remembered,
            "timed_requests": spent.timed,
            "token_counts": spent.timed_tokens,
            "read_tokens": tokens_known.then_some(spent.read_tokens),
            "kept_tokens": tokens_known.then_some(spent.kept_tokens),
            "written_tokens": tokens_known.then_some(spent.written_tokens),
        });
        if let Some(elapsed) = spent.after_wake {
            parts["after_wake"] = json!(tenths(ms(elapsed)));
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_of_a_call_add_up_to_its_whole() {
        let parts = Parts::new(Uuid::nil(), Lane::Waited);
        parts.waited(Duration::from_millis(40));
        let reply = json!({"timings": {
            "prompt_ms": 100.0, "predicted_ms": 20.0, "prompt_n": 300, "cache_n": 50, "predicted_n": 2,
        }});
        parts.asked(Duration::from_millis(150), &reply);
        parts.asked(Duration::from_millis(130), &reply);
        assert_eq!(
            parts.adding_up_to(Duration::from_millis(330)),
            json!({
                "request_id": Uuid::nil(), "lane": "Waited", "joined_request_id": null,
                "timed_requests": 2, "token_counts": 2,
                "turn": 40.0, "mike": 10.0, "unanswered": 0.0, "between": 40.0, "read": 200.0, "write": 40.0,
                "requests": 2, "remembered": 0, "read_tokens": 600, "kept_tokens": 100, "written_tokens": 4,
            })
        );
    }

    #[test]
    fn a_request_still_open_at_the_end_is_not_counted_as_our_own_work() {
        let parts = Parts::new(Uuid::nil(), Lane::Waited);
        parts.asking();
        let open = parts.adding_up_to(Duration::ZERO)["unanswered"].as_f64();
        assert!(open.is_some_and(|ms| ms >= 0.0));
        assert!(parts.spent.lock().is_ok_and(|spent| spent.asking.is_some()));
        parts.asked(Duration::from_millis(5), &json!({}));
        assert_eq!(
            parts.adding_up_to(Duration::from_millis(5))["unanswered"],
            json!(0.0)
        );
    }

    #[test]
    fn a_reply_without_timings_counts_as_time_between() {
        let parts = Parts::new(Uuid::nil(), Lane::Waited);
        parts.asked(Duration::from_millis(30), &json!({}));
        let times = parts.adding_up_to(Duration::from_millis(30));
        assert_eq!(times["between"], json!(30.0));
        assert_eq!(times["read"], Value::Null);
        assert_eq!(times["write"], Value::Null);
        assert_eq!(times["read_tokens"], Value::Null);
        assert_eq!(times["timed_requests"], 0);
    }
}
