use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};

use super::ShellRun;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Placed {
    pub then: Option<Arc<Vec<(i64, String)>>>,
    pub late: bool,
}

impl Placed {
    pub fn read_later(folders: Option<&Value>) -> Self {
        let by_folder: Option<BTreeMap<String, Vec<i64>>> =
            folders.and_then(|folders| serde_json::from_value(folders.clone()).ok());
        let then = by_folder.map(|by_folder| {
            let each = |(folder, sessions): (String, Vec<i64>)| {
                sessions
                    .into_iter()
                    .map(move |session| (session, folder.clone()))
            };
            Arc::new(by_folder.into_iter().flat_map(each).collect())
        });
        Self { then, late: true }
    }

    pub fn by_present_folder(&self) -> bool {
        !self.late || self.then.is_none()
    }

    pub fn columns(&self) -> (Vec<i64>, Vec<String>) {
        self.then
            .iter()
            .flat_map(|then| then.iter().cloned())
            .unzip()
    }

    pub fn counting(&self, runs: &[ShellRun]) -> Self {
        let mut then = self.then.as_deref().cloned().unwrap_or_default();
        for run in runs {
            if let Some(cwd) = &run.cwd
                && !then.iter().any(|(session, _)| *session == run.session_id)
            {
                then.push((run.session_id, cwd.clone()));
            }
        }
        Self {
            then: Some(Arc::new(then)),
            late: self.late,
        }
    }

    pub fn by_folder(&self) -> Value {
        let Some(then) = &self.then else {
            return Value::Null;
        };
        let mut folders: BTreeMap<&str, Vec<i64>> = BTreeMap::new();
        for (session, folder) in then.iter() {
            folders.entry(folder).or_default().push(*session);
        }
        json!(folders)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_are_read_back_in_the_folders_they_were_recorded_in() {
        let recorded = Placed {
            then: Some(Arc::new(vec![
                (3, "/w".into()),
                (7, "/w/a".into()),
                (9, "/w".into()),
            ])),
            late: false,
        };
        let stored = recorded.by_folder();
        assert_eq!(stored, json!({"/w": [3, 9], "/w/a": [7]}));
        let read = Placed::read_later(Some(&stored));
        let folders = ["/w", "/w", "/w/a"].map(str::to_owned).to_vec();
        assert_eq!(read.columns(), (vec![3, 9, 7], folders));
        assert!(!read.by_present_folder());
    }

    #[test]
    fn a_change_recorded_without_folders_goes_by_the_present_ones() {
        for stored in [None, Some(Value::Null)] {
            let read = Placed::read_later(stored.as_ref());
            assert!(read.late && read.by_present_folder());
            assert_eq!(read.by_folder(), Value::Null);
        }
    }
}
