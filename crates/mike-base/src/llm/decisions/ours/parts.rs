use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

#[derive(Debug, Default)]
pub struct Parts(Mutex<Spent>);

#[derive(Debug, Default, Clone)]
struct Spent {
    turn: f64,
    asking: Option<Instant>,
    asked: f64,
    read: f64,
    write: f64,
    requests: u32,
    read_tokens: i64,
    kept_tokens: i64,
    written_tokens: i64,
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1_000.0
}

fn tenths(value: f64) -> f64 {
    (value.max(0.0) * 10.0).round() / 10.0
}

impl Parts {
    fn change(&self, change: impl FnOnce(&mut Spent)) {
        let mut spent = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        change(&mut spent);
    }

    pub fn waited(&self, time: Duration) {
        self.change(|spent| spent.turn += ms(time));
    }

    pub fn asking(&self) {
        self.change(|spent| spent.asking = Some(Instant::now()));
    }

    pub fn asked(&self, time: Duration, reply: &Value) {
        let timing = |name: &str| reply["timings"][name].as_f64().unwrap_or(0.0);
        let count = |name: &str| reply["timings"][name].as_i64().unwrap_or(0);
        self.change(|spent| {
            spent.asking = None;
            spent.requests += 1;
            spent.asked += ms(time);
            spent.read += timing("prompt_ms");
            spent.write += timing("predicted_ms");
            spent.read_tokens += count("prompt_n");
            spent.kept_tokens += count("cache_n");
            spent.written_tokens += count("predicted_n");
        });
    }

    pub fn adding_up_to(&self, whole: Duration) -> Value {
        let mut spent = Spent::default();
        self.change(|now| spent = now.clone());
        let open = spent.asking.map_or(0.0, |since| ms(since.elapsed()));
        json!({
            "turn": tenths(spent.turn),
            "mike": tenths(ms(whole) - spent.turn - spent.asked - open),
            "unanswered": tenths(open),
            "between": tenths(spent.asked - spent.read - spent.write),
            "read": tenths(spent.read),
            "write": tenths(spent.write),
            "requests": spent.requests,
            "read_tokens": spent.read_tokens,
            "kept_tokens": spent.kept_tokens,
            "written_tokens": spent.written_tokens,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_of_a_call_add_up_to_its_whole() {
        let parts = Parts::default();
        parts.waited(Duration::from_millis(40));
        let reply = json!({"timings": {
            "prompt_ms": 100.0, "predicted_ms": 20.0, "prompt_n": 300, "cache_n": 50, "predicted_n": 2,
        }});
        parts.asked(Duration::from_millis(150), &reply);
        parts.asked(Duration::from_millis(130), &reply);
        assert_eq!(
            parts.adding_up_to(Duration::from_millis(330)),
            json!({
                "turn": 40.0, "mike": 10.0, "unanswered": 0.0, "between": 40.0, "read": 200.0, "write": 40.0,
                "requests": 2, "read_tokens": 600, "kept_tokens": 100, "written_tokens": 4,
            })
        );
    }

    #[test]
    fn a_request_still_open_at_the_end_is_not_counted_as_our_own_work() {
        let parts = Parts::default();
        parts.asking();
        let open = parts.adding_up_to(Duration::ZERO)["unanswered"].as_f64();
        assert!(open.is_some_and(|ms| ms >= 0.0));
        assert!(parts.0.lock().is_ok_and(|spent| spent.asking.is_some()));
        parts.asked(Duration::from_millis(5), &json!({}));
        assert_eq!(
            parts.adding_up_to(Duration::from_millis(5))["unanswered"],
            json!(0.0)
        );
    }

    #[test]
    fn a_reply_without_timings_counts_as_time_between() {
        let parts = Parts::default();
        parts.asked(Duration::from_millis(30), &json!({}));
        assert_eq!(
            parts.adding_up_to(Duration::from_millis(30))["between"],
            json!(30.0)
        );
    }
}
