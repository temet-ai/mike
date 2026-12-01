use dashmap::DashMap;

const CAPACITY: usize = 256;

#[derive(Default)]
struct NewestEvents(DashMap<String, i64>);

#[derive(Default)]
struct NewestCommits(DashMap<String, i64>);

fn note(map: &DashMap<String, i64>, checkouts: &[Option<String>], ids: &[i64]) {
    if map.len() >= CAPACITY {
        map.clear();
    }
    for (checkout, id) in checkouts.iter().zip(ids) {
        let Some(checkout) = checkout else {
            continue;
        };
        map.entry(checkout.clone())
            .and_modify(|seen| *seen = (*seen).max(*id))
            .or_insert(*id);
    }
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub fn note_change_events(self, checkouts: &[Option<String>], ids: &[i64]) {
        note(&self.memo::<NewestEvents>().0, checkouts, ids);
    }

    pub fn newest_written_change_event(self, checkout: &str) -> Option<i64> {
        self.memo::<NewestEvents>().0.get(checkout).map(|id| *id)
    }

    pub fn note_commit_events(self, checkouts: &[Option<String>], ids: &[i64]) {
        note(&self.memo::<NewestCommits>().0, checkouts, ids);
    }

    pub fn newest_written_commit(self, checkouts: &[String]) -> Option<i64> {
        let commits = self.memo::<NewestCommits>();
        checkouts
            .iter()
            .filter_map(|checkout| commits.0.get(checkout).map(|id| *id))
            .max()
    }
}
