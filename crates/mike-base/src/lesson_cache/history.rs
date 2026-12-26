use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use super::marks::LessonOutcome;
use super::relevance::LessonRelevance;
use super::situation::LessonSituation;

impl LessonRelevance {
    pub async fn replace_situations(&self, model: &str, rows: Vec<LessonSituation>) {
        let mut state = self.state.lock().await;
        if state.model == model {
            state.situations.replace(rows, Instant::now());
        }
    }

    pub async fn situations_due(&self) -> bool {
        self.state.lock().await.situations.due(Instant::now())
    }

    pub async fn lose_situations(&self) {
        self.state.lock().await.situations.lose(Instant::now());
    }

    pub async fn replace_outcomes(&self, rows: Vec<LessonOutcome>) {
        let mut state = self.state.lock().await;
        state.outcomes.replace(rows, Instant::now());
    }

    pub async fn outcomes_due(&self) -> bool {
        self.state.lock().await.outcomes.due(Instant::now())
    }

    pub async fn lose_outcomes(&self) {
        self.state.lock().await.outcomes.lose(Instant::now());
    }

    pub async fn lose_history(&self) {
        self.lose_outcomes().await;
        self.lose_situations().await;
    }

    pub async fn forget_history_of(&self, lessons: &[i64]) {
        if lessons.is_empty() {
            return;
        }
        let mut state = self.state.lock().await;
        state.outcomes.forget(lessons);
        state.situations.forget(lessons);
        let provable: HashSet<i64> = self
            .provable
            .load()
            .iter()
            .copied()
            .filter(|lesson| !lessons.contains(lesson))
            .collect();
        self.provable.store(Arc::new(provable));
    }
}
