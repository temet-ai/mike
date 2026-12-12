use serde_json::{Map, Value};

use super::splice_raw::{RawMember, RawNode, parse};
use crate::wire::manifest::ByteRange;

pub use super::splice_fence::ThinkingFence;

#[cfg(any(test, feature = "test-seams"))]
pub use super::splice_test_support::{assert_changed_only_within, locate_pointer};

const LCS_LIMIT: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Splice {
    pub range: ByteRange,
    pub pointer: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unspliceable {
    NotJson,
    DuplicateKey,
    AlignmentLimit,
    Serialize,
    Overlap,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplicedBody {
    pub bytes: Vec<u8>,
    pub splices: Vec<Splice>,
}

pub fn splice_edit(raw: &[u8], edited: &Value) -> Result<SplicedBody, Unspliceable> {
    let splices = diff_splices(raw, edited)?;
    let bytes = apply_splices(raw, &splices).ok_or(Unspliceable::Overlap)?;
    Ok(SplicedBody { bytes, splices })
}

pub fn diff_splices(raw: &[u8], edited: &Value) -> Result<Vec<Splice>, Unspliceable> {
    let root = parse(raw).ok_or(Unspliceable::NotJson)?;
    let mut differ = Differ {
        raw,
        out: Vec::new(),
    };
    differ.node(&root, edited, "")?;
    let mut splices = differ.out;
    splices.sort_by_key(|s| (s.range.start, s.range.end));
    Ok(splices)
}

pub fn apply_splices(raw: &[u8], splices: &[Splice]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(raw.len());
    let mut cursor = 0usize;
    for splice in splices {
        if splice.range.start < cursor || splice.range.end < splice.range.start {
            return None;
        }
        out.extend_from_slice(raw.get(cursor..splice.range.start)?);
        out.extend_from_slice(&splice.bytes);
        cursor = splice.range.end;
    }
    out.extend_from_slice(raw.get(cursor..)?);
    Some(out)
}

pub fn pointer_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

enum Op<'n> {
    Keep {
        old: usize,
        new: &'n Value,
        equal: bool,
    },
    Remove(usize),
    Insert(Vec<u8>),
}

struct Gap<'g> {
    container: ByteRange,
    spans: &'g [ByteRange],
    prev: Option<usize>,
    next: Option<usize>,
}

struct Differ<'r> {
    raw: &'r [u8],
    out: Vec<Splice>,
}

impl Differ<'_> {
    fn node(&mut self, old: &RawNode, new: &Value, ptr: &str) -> Result<(), Unspliceable> {
        match (old, new) {
            (RawNode::Object { span, members }, Value::Object(map)) => {
                self.object(*span, members, map, ptr)
            }
            (RawNode::Array { span, items }, Value::Array(new_items)) => {
                self.array(*span, items, new_items, ptr)
            }
            _ if self.equal(old, new) => Ok(()),
            _ => self.replace(old.span(), new, ptr),
        }
    }

    fn replace(&mut self, range: ByteRange, new: &Value, ptr: &str) -> Result<(), Unspliceable> {
        let bytes = serde_json::to_vec(new).map_err(|_| Unspliceable::Serialize)?;
        self.out.push(Splice {
            range,
            pointer: ptr.to_string(),
            bytes,
        });
        Ok(())
    }

    fn equal(&self, old: &RawNode, new: &Value) -> bool {
        match (old, new) {
            (RawNode::Object { members, .. }, Value::Object(map)) => {
                let mut seen = std::collections::HashSet::with_capacity(members.len());
                members.len() == map.len()
                    && members.iter().all(|m| {
                        seen.insert(m.key.as_str())
                            && map.get(&m.key).is_some_and(|v| self.equal(&m.value, v))
                    })
            }
            (RawNode::Array { items, .. }, Value::Array(new_items)) => {
                items.len() == new_items.len()
                    && items.iter().zip(new_items).all(|(o, n)| self.equal(o, n))
            }
            (RawNode::Scalar { span }, scalar) if !scalar.is_object() && !scalar.is_array() => self
                .raw
                .get(span.start..span.end)
                .and_then(|bytes| serde_json::from_slice::<Value>(bytes).ok())
                .is_some_and(|parsed| parsed == *scalar),
            _ => false,
        }
    }

    fn object(
        &mut self,
        span: ByteRange,
        members: &[RawMember],
        map: &Map<String, Value>,
        ptr: &str,
    ) -> Result<(), Unspliceable> {
        let mut seen = std::collections::HashSet::with_capacity(members.len());
        if !members.iter().all(|m| seen.insert(m.key.as_str())) {
            return Err(Unspliceable::DuplicateKey);
        }
        let mut ops: Vec<Op<'_>> = Vec::with_capacity(members.len());
        for (idx, member) in members.iter().enumerate() {
            ops.push(match map.get(&member.key) {
                Some(new) => Op::Keep {
                    old: idx,
                    new,
                    equal: false,
                },
                None => Op::Remove(idx),
            });
        }
        for (key, value) in map.iter().filter(|(k, _)| !seen.contains(k.as_str())) {
            let mut bytes = serde_json::to_vec(key).map_err(|_| Unspliceable::Serialize)?;
            bytes.push(b':');
            bytes.extend(serde_json::to_vec(value).map_err(|_| Unspliceable::Serialize)?);
            ops.push(Op::Insert(bytes));
        }
        let spans: Vec<ByteRange> = members.iter().map(|m| m.span).collect();
        self.apply_ops(span, &spans, ops, ptr, |idx| {
            let member = &members[idx];
            (
                &member.value,
                format!("{ptr}/{}", pointer_token(&member.key)),
            )
        })
    }

    fn array(
        &mut self,
        span: ByteRange,
        items: &[RawNode],
        new_items: &[Value],
        ptr: &str,
    ) -> Result<(), Unspliceable> {
        let ops = self.align(items, new_items)?;
        let spans: Vec<ByteRange> = items.iter().map(RawNode::span).collect();
        self.apply_ops(span, &spans, ops, ptr, |idx| {
            (&items[idx], format!("{ptr}/{idx}"))
        })
    }

    fn apply_ops<'a, F>(
        &mut self,
        container: ByteRange,
        spans: &[ByteRange],
        ops: Vec<Op<'_>>,
        ptr: &str,
        child: F,
    ) -> Result<(), Unspliceable>
    where
        F: Fn(usize) -> (&'a RawNode, String),
    {
        let mut prev = None;
        let mut removed: Vec<usize> = Vec::new();
        let mut inserted: Vec<Vec<u8>> = Vec::new();
        for op in ops {
            match op {
                Op::Remove(idx) => removed.push(idx),
                Op::Insert(bytes) => inserted.push(bytes),
                Op::Keep { old, new, equal } => {
                    let gap = Gap {
                        container,
                        spans,
                        prev,
                        next: Some(old),
                    };
                    self.gap(&gap, &removed, &inserted, ptr);
                    removed.clear();
                    inserted.clear();
                    if !equal {
                        let (node, child_ptr) = child(old);
                        self.node(node, new, &child_ptr)?;
                    }
                    prev = Some(old);
                }
            }
        }
        let gap = Gap {
            container,
            spans,
            prev,
            next: None,
        };
        self.gap(&gap, &removed, &inserted, ptr);
        Ok(())
    }

    fn gap(&mut self, gap: &Gap<'_>, removed: &[usize], inserted: &[Vec<u8>], ptr: &str) {
        if removed.is_empty() && inserted.is_empty() {
            return;
        }
        let joined = inserted.join(&b","[..]);
        let (start, end, bytes) = match (gap.prev, gap.next) {
            (Some(prev), _) => {
                let start = gap.spans[prev].end;
                let end = removed.last().map_or(start, |&r| gap.spans[r].end);
                let bytes = if joined.is_empty() {
                    Vec::new()
                } else {
                    [&b","[..], &joined].concat()
                };
                (start, end, bytes)
            }
            (None, Some(next)) => {
                let end = gap.spans[next].start;
                let start = removed.first().map_or(end, |&r| gap.spans[r].start);
                let bytes = if joined.is_empty() {
                    Vec::new()
                } else {
                    [&joined[..], &b","[..]].concat()
                };
                (start, end, bytes)
            }
            (None, None) => (gap.container.start + 1, gap.container.end - 1, joined),
        };
        self.out.push(Splice {
            range: ByteRange { start, end },
            pointer: ptr.to_string(),
            bytes,
        });
    }

    fn align<'n>(&self, old: &[RawNode], new: &'n [Value]) -> Result<Vec<Op<'n>>, Unspliceable> {
        let shorter = old.len().min(new.len());
        let prefix = (0..shorter)
            .take_while(|&i| self.equal(&old[i], &new[i]))
            .count();
        let suffix = (0..shorter - prefix)
            .take_while(|&s| self.equal(&old[old.len() - 1 - s], &new[new.len() - 1 - s]))
            .count();
        let mid_old = prefix..old.len() - suffix;
        let mid_new = prefix..new.len() - suffix;

        let mut ops: Vec<Op<'n>> = (0..prefix)
            .map(|i| Op::Keep {
                old: i,
                new: &new[i],
                equal: true,
            })
            .collect();
        let mut cursor = (mid_old.start, mid_new.start);
        for (o, n) in self.matches(old, new, mid_old.clone(), mid_new.clone())? {
            pair_gap(&mut ops, new, (cursor.0..o, cursor.1..n))?;
            ops.push(Op::Keep {
                old: o,
                new: &new[n],
                equal: true,
            });
            cursor = (o + 1, n + 1);
        }
        pair_gap(
            &mut ops,
            new,
            (cursor.0..mid_old.end, cursor.1..mid_new.end),
        )?;
        ops.extend((0..suffix).rev().map(|s| Op::Keep {
            old: old.len() - 1 - s,
            new: &new[new.len() - 1 - s],
            equal: true,
        }));
        Ok(ops)
    }

    fn matches(
        &self,
        old: &[RawNode],
        new: &[Value],
        mid_old: std::ops::Range<usize>,
        mid_new: std::ops::Range<usize>,
    ) -> Result<Vec<(usize, usize)>, Unspliceable> {
        let (rows, cols) = (mid_old.len(), mid_new.len());
        if rows == 0 || cols == 0 {
            return Ok(Vec::new());
        }
        if rows > LCS_LIMIT / cols {
            return Err(Unspliceable::AlignmentLimit);
        }
        let eq: Vec<Vec<bool>> = mid_old
            .clone()
            .map(|o| {
                mid_new
                    .clone()
                    .map(|n| self.equal(&old[o], &new[n]))
                    .collect()
            })
            .collect();
        Ok(longest_common(&eq)
            .into_iter()
            .map(|(r, c)| (mid_old.start + r, mid_new.start + c))
            .collect())
    }
}

fn longest_common(eq: &[Vec<bool>]) -> Vec<(usize, usize)> {
    let rows = eq.len();
    let cols = eq.first().map_or(0, Vec::len);
    let mut table = vec![vec![0u32; cols + 1]; rows + 1];
    for r in (0..rows).rev() {
        for c in (0..cols).rev() {
            table[r][c] = if eq[r][c] {
                table[r + 1][c + 1] + 1
            } else {
                table[r + 1][c].max(table[r][c + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut r, mut c) = (0, 0);
    while r < rows && c < cols {
        if eq[r][c] {
            out.push((r, c));
            r += 1;
            c += 1;
        } else if table[r + 1][c] >= table[r][c + 1] {
            r += 1;
        } else {
            c += 1;
        }
    }
    out
}

fn pair_gap<'n>(
    ops: &mut Vec<Op<'n>>,
    new: &'n [Value],
    (old_range, new_range): (std::ops::Range<usize>, std::ops::Range<usize>),
) -> Result<(), Unspliceable> {
    let paired = old_range.len().min(new_range.len());
    for k in 0..paired {
        ops.push(Op::Keep {
            old: old_range.start + k,
            new: &new[new_range.start + k],
            equal: false,
        });
    }
    ops.extend((old_range.start + paired..old_range.end).map(Op::Remove));
    for item in &new[new_range.start + paired..new_range.end] {
        ops.push(Op::Insert(
            serde_json::to_vec(item).map_err(|_| Unspliceable::Serialize)?,
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "splice_tests.rs"]
pub mod splice_tests;
