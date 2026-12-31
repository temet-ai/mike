use sha2::{Digest, Sha256};

use super::known::{Page, Part};
use crate::bounded_map::BoundedMap;

const PARTS_KEPT: usize = 4_096;

type Same = [u8; 32];
type Scores = Vec<Vec<f32>>;

pub struct Kept(BoundedMap<Same, Scores>);

pub struct Split {
    pub open: Vec<Page>,
    pub known: Vec<(Part, Scores)>,
}

fn same(shared: &[u32], part: &Part) -> Same {
    let sizes = [shared.len(), part.ids.len(), part.marks.len()];
    let sizes = sizes.map(|size| u32::try_from(size).unwrap_or(u32::MAX));
    let questions = part.asked.iter().map(|asked| asked.question);
    let mut all = Sha256::new();
    sizes
        .into_iter()
        .chain(
            [shared, &part.ids, &part.marks]
                .into_iter()
                .flatten()
                .copied(),
        )
        .chain(questions)
        .for_each(|word| all.update(word.to_le_bytes()));
    all.finalize().into()
}

impl Kept {
    pub fn new() -> Self {
        Self(BoundedMap::new(PARTS_KEPT))
    }

    pub fn split(&self, pages: Vec<Page>) -> Split {
        let mut known = Vec::new();
        let mut open = Vec::new();
        for Page { shared, parts } in pages {
            let mut unknown = Vec::new();
            for part in parts {
                match self.0.get(&same(&shared, &part)) {
                    Some(scores) => known.push((part, scores)),
                    None => unknown.push(part),
                }
            }
            if !unknown.is_empty() {
                open.push(Page {
                    shared,
                    parts: unknown,
                });
            }
        }
        Split { open, known }
    }

    pub fn keep(&self, shared: &[u32], part: &Part, scores: &Scores) {
        self.0.insert(same(shared, part), scores.clone());
    }
}
