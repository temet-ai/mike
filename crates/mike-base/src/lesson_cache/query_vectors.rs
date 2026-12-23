use std::collections::{HashMap, VecDeque};

pub(super) const CAPACITY: usize = 128;

#[derive(Debug, Default)]
pub(super) struct QueryVectors {
    by_key: HashMap<String, Vec<f32>>,
    least_used_first: VecDeque<String>,
}

impl QueryVectors {
    pub(super) fn get(&self, key: &str) -> Option<&[f32]> {
        self.by_key.get(key).map(Vec::as_slice)
    }

    pub(super) fn contains(&self, key: &str) -> bool {
        self.by_key.contains_key(key)
    }

    pub(super) fn touch(&mut self, key: &str) -> bool {
        let found = self.contains(key);
        if found {
            self.least_used_first.retain(|used| used != key);
            self.least_used_first.push_back(key.to_owned());
        }
        found
    }

    pub(super) fn insert(&mut self, key: String, vector: Vec<f32>) {
        self.by_key.insert(key.clone(), vector);
        self.least_used_first.retain(|used| *used != key);
        self.least_used_first.push_back(key);
        if self.by_key.len() > CAPACITY
            && let Some(oldest) = self.least_used_first.pop_front()
        {
            self.by_key.remove(&oldest);
        }
    }

    pub(super) fn clear(&mut self) {
        self.by_key.clear();
        self.least_used_first.clear();
    }
}
