use std::fmt::Write as _;

use super::assessment::Finding;
use super::text::{chars, shortened};

pub const ROOM: usize = 3_000;
const HEADING_CHARS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carried {
    pub checkpoint_id: i64,
    pub project: String,
    pub version: i32,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub key: String,
    pub finding: Finding,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Section {
    pub text: String,
    pub checkpoints: Vec<i64>,
    pub findings: Vec<Shown>,
    pub waiting: usize,
}

struct Line {
    checkpoint: usize,
    key: String,
    finding: Finding,
    detailed: bool,
}

impl Line {
    fn render(&self) -> String {
        if self.finding.detail.is_empty() {
            format!("- {} {}\n", self.key, self.finding.point)
        } else if self.detailed {
            format!(
                "- {} {} - {}\n",
                self.key, self.finding.point, self.finding.detail
            )
        } else {
            format!("- {} {} *\n", self.key, self.finding.point)
        }
    }
}

fn heading(carried: &Carried) -> String {
    let tail = format!(
        " v{}, checkpoint {}:\n",
        carried.version, carried.checkpoint_id
    );
    let room = HEADING_CHARS.saturating_sub(chars(&tail) + "From ".len());
    format!("From {}{tail}", shortened(&carried.project, room))
}

pub fn section(carried: &[Carried]) -> Section {
    let mut lines: Vec<Line> = Vec::new();
    let mut headings: Vec<String> = Vec::new();
    let mut size = 0;
    for (index, checkpoint) in carried.iter().enumerate() {
        let head = heading(checkpoint);
        let points: Vec<Line> = checkpoint
            .findings
            .iter()
            .enumerate()
            .map(|(n, finding)| Line {
                checkpoint: index,
                key: format!("M{}", lines.len() + n + 1),
                finding: finding.from_project(&checkpoint.project),
                detailed: false,
            })
            .collect();
        let needed = chars(&head) + points.iter().map(|l| chars(&l.render())).sum::<usize>();
        if size + needed > ROOM {
            break;
        }
        size += needed;
        headings.push(head);
        lines.extend(points);
    }
    add_details(&mut lines, headings.len(), ROOM - size);
    Section {
        text: render(&headings, &lines),
        checkpoints: carried[..headings.len()]
            .iter()
            .map(|c| c.checkpoint_id)
            .collect(),
        waiting: carried.len() - headings.len(),
        findings: lines
            .into_iter()
            .map(|line| Shown {
                key: line.key,
                finding: line.finding,
            })
            .collect(),
    }
}

fn add_details(lines: &mut [Line], checkpoints: usize, mut room: usize) {
    let mut turns: Vec<(usize, usize, usize)> = Vec::new();
    for checkpoint in 0..checkpoints {
        let own = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.checkpoint == checkpoint);
        turns.extend(
            own.enumerate()
                .map(|(turn, (at, _))| (turn, checkpoint, at)),
        );
    }
    turns.sort_unstable();
    for (_, _, at) in turns {
        let line = &mut lines[at];
        let before = chars(&line.render());
        line.detailed = true;
        let more = chars(&line.render()).saturating_sub(before);
        if more > room {
            line.detailed = false;
        } else {
            room -= more;
        }
    }
}

fn render(headings: &[String], lines: &[Line]) -> String {
    let mut out = String::new();
    for (index, head) in headings.iter().enumerate() {
        let _ = write!(out, "{head}");
        for line in lines.iter().filter(|line| line.checkpoint == index) {
            let _ = write!(out, "{}", line.render());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn greatest(checkpoint_id: i64) -> Carried {
        Carried {
            checkpoint_id,
            project: "a-project-with-a-long-name/".repeat(8),
            version: 12_345,
            findings: (0..10)
                .map(|n| {
                    Finding::new(
                        &format!("{checkpoint_id}-{n} {}", "p".repeat(200)),
                        &format!("{checkpoint_id}-{n} {}", "d".repeat(300)),
                    )
                })
                .collect(),
        }
    }

    #[test]
    fn two_checkpoints_of_the_greatest_size_fit_with_every_point_and_a_third_waits_whole() {
        let carried = [
            greatest(1_000_001),
            greatest(1_000_002),
            greatest(1_000_003),
        ];
        let section = section(&carried);
        assert!(chars(&section.text) <= ROOM, "{}", chars(&section.text));
        assert_eq!(section.checkpoints, [1_000_001, 1_000_002]);
        assert_eq!((section.findings.len(), section.waiting), (20, 1));
        for finding in carried[..2].iter().flat_map(|c| &c.findings) {
            assert!(section.text.contains(&finding.point));
        }
        assert!(!section.text.contains("1000003-"));
    }

    #[test]
    fn details_are_given_one_from_each_project_in_turn_and_marked_when_left_out() {
        let mut carried = [greatest(1), greatest(2)];
        for checkpoint in &mut carried {
            checkpoint.findings.truncate(6);
        }
        let section = section(&carried);
        let detailed = |n: usize| section.text.contains(&carried[n].findings[0].detail);
        assert!(detailed(0) && detailed(1));
        assert!(section.text.contains(" *\n"));
        assert!(chars(&section.text) <= ROOM);
        let full = &section.findings[11].finding;
        assert_eq!(full.detail, carried[1].findings[5].detail);
        assert!(full.project.is_some());
    }
}
