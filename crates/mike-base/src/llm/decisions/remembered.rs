use std::hash::Hash;

use super::point::Decider;
use crate::bounded_map::BoundedMap;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Answerer(String);

impl Answerer {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn for_tests(name: &str) -> Self {
        Self(name.to_owned())
    }
}

impl Decider {
    pub fn answerer(&self, question_set: &str) -> Answerer {
        Answerer(format!(
            "{question_set}/{}/{}",
            self.mode.as_str(),
            self.answerer_revision(question_set)
        ))
    }
}

pub struct Remembered<K: Hash + Eq, V> {
    entries: BoundedMap<K, (Answerer, V)>,
}

impl<K: Hash + Eq, V: Clone> Remembered<K, V> {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: BoundedMap::new(capacity),
        }
    }

    pub fn put(&self, by: &Answerer, key: K, value: V) {
        self.entries.insert(key, (by.clone(), value));
    }

    pub fn get(&self, by: &Answerer, key: &K) -> Option<V> {
        let (from, value) = self.entries.get(key)?;
        (from == *by).then_some(value)
    }

    pub fn holds(&self, by: &Answerer, key: &K) -> bool {
        self.get(by, key).is_some()
    }

    pub fn last_given(&self, key: &K) -> Option<V> {
        self.entries.get(key).map(|(_, value)| value)
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn forget(&self, key: &K) {
        self.entries.remove(key);
    }

    #[cfg(any(test, feature = "test-seams"))]
    pub fn forget_all(&self) {
        self.entries.forget_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_counts_only_for_the_answerer_that_gave_it() {
        let kept: Remembered<i64, Option<bool>> = Remembered::new(4);
        let (before, after) = (Answerer::for_tests("m"), Answerer::for_tests("m+fit"));
        kept.put(&before, 1, Some(true));
        assert_eq!(kept.get(&before, &1), Some(Some(true)));
        assert_eq!(kept.get(&after, &1), None, "a fitted model came into force");
        assert_eq!(kept.last_given(&1), Some(Some(true)));

        kept.put(&after, 1, None);
        assert!(kept.holds(&after, &1), "being unsure is an answer too");
        assert_eq!(kept.get(&before, &1), None, "it was taken back");
    }
}
