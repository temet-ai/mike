use super::author_ref::Moved;
use super::record::{Burst, Changed, Marked, Unnamed, Windows};
use crate::change_record::ChangeKind;
use crate::store::persistence::change_record::author_questions::AuthorQuestion;

#[derive(Debug)]
pub struct Waiting {
    pub checkout: String,
    pub burst: Burst,
}

fn moved(kind: ChangeKind, row: &AuthorQuestion) -> Option<Moved> {
    match kind {
        ChangeKind::Commit => row.branch.clone().map(Moved::Branch),
        ChangeKind::Push => row.pushed.clone().map(|tip| Moved::Remote { tip }),
        _ => None,
    }
}

fn changed(row: &AuthorQuestion) -> Option<Changed> {
    let kind = ChangeKind::parse(&row.kind)?;
    if matches!(kind, ChangeKind::Edit | ChangeKind::ShellChange) {
        return Some(Changed::File {
            path: row.path.clone()?,
            before_sha: row.before_sha.clone(),
            after_sha: row.after_sha.clone(),
        });
    }
    Some(Changed::Ref {
        kind,
        seat: row.seat,
        moved: moved(kind, row)?,
    })
}

fn marked(row: &AuthorQuestion) -> Option<Marked> {
    let candidates = serde_json::from_value(row.candidates.clone()?).ok()?;
    Some(Marked {
        candidates,
        ref_home: row.ref_home.clone(),
    })
}

pub fn bursts(rows: &[AuthorQuestion]) -> Vec<Waiting> {
    let mut all: Vec<Waiting> = Vec::new();
    for row in rows {
        let windows = Windows {
            edits_from: row.edits_from,
            shells_from: row.shells_from,
            changed_at: row.changed_at,
        };
        let Some(change) = changed(row) else {
            continue;
        };
        let unnamed = Unnamed {
            id: row.change_event_id,
            change,
            marked: marked(row),
        };
        let same = all
            .iter_mut()
            .find(|waiting| waiting.checkout == row.checkout && waiting.burst.windows == windows);
        match same {
            Some(waiting) => waiting.burst.changes.push(unnamed),
            None => all.push(Waiting {
                checkout: row.checkout.clone(),
                burst: Burst {
                    windows,
                    changes: vec![unnamed],
                },
            }),
        }
    }
    all
}
