use std::collections::HashSet;

use serde_json::Value;

const PAIRING_LIMIT: usize = 4096;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Kept {
    items: usize,
    bytes: usize,
}

impl Kept {
    fn between(old: &Value, new: &Value) -> Self {
        Self {
            items: usize::from(old == new),
            bytes: shared_bytes(old, new),
        }
    }

    fn plus(self, other: Self) -> Self {
        Self {
            items: self.items + other.items,
            bytes: self.bytes + other.bytes,
        }
    }
}

pub(super) fn pair_items(old: &[Value], new: &[Value]) -> Option<Vec<(usize, usize)>> {
    if new.is_empty() || old.len() <= PAIRING_LIMIT / new.len() {
        return Some(pair_by_most_kept(old, new));
    }
    edited_in_place(old, new).then(|| (0..old.len()).map(|i| (i, i)).collect())
}

fn edited_in_place(old: &[Value], new: &[Value]) -> bool {
    let changed = || old.iter().zip(new).filter(|(o, n)| o != n);
    let replaced: HashSet<&Value> = changed().map(|(o, _)| o).collect();
    old.len() == new.len() && !changed().any(|(_, n)| replaced.contains(n))
}

fn pair_by_most_kept(old: &[Value], new: &[Value]) -> Vec<(usize, usize)> {
    let mut best = vec![vec![Kept::default(); new.len() + 1]; old.len() + 1];
    for o in (0..old.len()).rev() {
        for n in (0..new.len()).rev() {
            best[o][n] = best[o + 1][n + 1]
                .plus(Kept::between(&old[o], &new[n]))
                .max(best[o + 1][n])
                .max(best[o][n + 1]);
        }
    }
    let mut pairs = Vec::new();
    let (mut o, mut n) = (0, 0);
    while o < old.len() && n < new.len() {
        let paired = best[o + 1][n + 1].plus(Kept::between(&old[o], &new[n]));
        if best[o][n] == paired {
            pairs.push((o, n));
            o += 1;
            n += 1;
        } else if best[o][n] == best[o + 1][n] {
            o += 1;
        } else {
            n += 1;
        }
    }
    pairs
}

fn shared_bytes(old: &Value, new: &Value) -> usize {
    match (old, new) {
        (Value::Object(old), Value::Object(new)) => old
            .iter()
            .filter_map(|(key, value)| Some(key.len() + shared_bytes(value, new.get(key)?)))
            .sum(),
        (Value::Array(old), Value::Array(new)) => {
            old.iter().zip(new).map(|(o, n)| shared_bytes(o, n)).sum()
        }
        (Value::String(old), Value::String(new)) => shared_ends(old.as_bytes(), new.as_bytes()),
        _ => usize::from(old == new),
    }
}

fn shared_ends(old: &[u8], new: &[u8]) -> usize {
    let head = old.iter().zip(new).take_while(|(o, n)| o == n).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(o, n)| o == n)
        .count();
    head + tail
}
