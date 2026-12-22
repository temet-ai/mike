use std::path::{Component, Path};

use serde::Deserialize;
use serde_json::Value;

use crate::store::persistence::wright::{FollowupDraft, NewFinding, QuestionAnswer};

pub(crate) const FINDING_FILE: &str = "finding.json";
const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_TEXT: usize = 16 * 1024;
const MAX_EVIDENCE: usize = 100;
const MAX_REF: usize = 1024;
const KINDS: [&str; 5] = ["code_defect", "config", "leftover", "external", "unknown"];
const MAX_FOLLOWUPS: usize = 10;
const MAX_TITLE: usize = 200;
const FOLLOWUP_KINDS: [&str; 4] = ["check_tuning", "code_defect", "hardening", "root_cause"];
const EVIDENCE_KINDS: [&str; 8] = [
    "request", "problem", "episode", "file", "log", "session", "finding", "repair",
];
pub(crate) const MAX_QUESTIONS: usize = 5;
pub(crate) const MAX_QUESTION: usize = 400;
pub(crate) const MAX_RULED_OUT: usize = 10;
pub(crate) const MAX_RULED_OUT_TEXT: usize = 200;
const MAX_ANSWERS: usize = 100;
const MAX_ANSWER: usize = 2000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct EvidenceRef {
    kind: String,
    #[serde(rename = "ref")]
    reference: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FindingDoc {
    symptom: String,
    suspected_cause: String,
    confirmed_cause: Option<String>,
    cause_established: bool,
    owning_part: Option<String>,
    kind: String,
    remedy: String,
    evidence: Vec<EvidenceRef>,
    #[serde(default)]
    followups: Vec<FollowupDoc>,
    #[serde(default)]
    open_questions: Vec<String>,
    #[serde(default)]
    answered_questions: Vec<AnswerDoc>,
    #[serde(default)]
    ruled_out: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerDoc {
    id: i64,
    answer: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FollowupDoc {
    kind: String,
    title: String,
    body: String,
    owning_part: Option<String>,
    same_as: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Validated {
    pub(crate) finding: NewFinding,
    pub(crate) followups: Vec<FollowupDraft>,
    pub(crate) questions: Vec<String>,
    pub(crate) answers: Vec<QuestionAnswer>,
    pub(crate) ruled_out: Vec<String>,
}

fn one_line(field: &str, value: &str, max: usize) -> Result<String, String> {
    let words: Vec<&str> = value
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect();
    let line = words.join(" ");
    let length = line.chars().count();
    if length == 0 {
        return Err(format!("{field} is empty"));
    }
    if length > max {
        return Err(format!(
            "{field} is {length} characters; at most {max} are kept"
        ));
    }
    Ok(line)
}

fn lines(field: &str, values: &[String], count: usize, max: usize) -> Result<Vec<String>, String> {
    if values.len() > count {
        return Err(format!(
            "{field} has {} entries; at most {count} are kept",
            values.len()
        ));
    }
    values
        .iter()
        .enumerate()
        .map(|(n, value)| one_line(&format!("{field}[{n}]"), value, max))
        .collect()
}

fn answers(docs: &[AnswerDoc]) -> Result<Vec<QuestionAnswer>, String> {
    if docs.len() > MAX_ANSWERS {
        return Err(format!(
            "answered_questions has {} entries; at most {MAX_ANSWERS} are kept",
            docs.len()
        ));
    }
    docs.iter()
        .enumerate()
        .map(|(n, doc)| {
            let field = format!("answered_questions[{n}].answer");
            Ok(QuestionAnswer {
                id: doc.id,
                answer: one_line(&field, &doc.answer, MAX_ANSWER)?,
            })
        })
        .collect()
}

fn suspected(doc: &FindingDoc, confirmed: Option<&str>) -> Result<String, String> {
    match confirmed {
        Some(confirmed) if doc.suspected_cause.trim().is_empty() => {
            text("suspected_cause", confirmed)
        }
        _ => text("suspected_cause", &doc.suspected_cause),
    }
}

fn text(field: &str, value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} is empty"));
    }
    if trimmed.len() > MAX_TEXT {
        return Err(format!(
            "{field} is {} bytes; at most {MAX_TEXT} are kept",
            trimmed.len()
        ));
    }
    Ok(trimmed.to_owned())
}

fn optional(field: &str, value: Option<&str>) -> Result<Option<String>, String> {
    value
        .filter(|v| !v.trim().is_empty())
        .map(|v| text(field, v))
        .transpose()
}

fn owning_part(part: &str, repo: &Path) -> Result<String, String> {
    let path = Path::new(part);
    let relative = path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if !relative {
        return Err(format!(
            "owning_part `{part}` must be a path inside the repository, without `..` or a leading `/`"
        ));
    }
    if !repo.join(path).exists() {
        return Err(format!(
            "owning_part `{part}` does not exist in the repository"
        ));
    }
    Ok(part.trim_start_matches("./").to_owned())
}

fn evidence(items: &[EvidenceRef]) -> Result<Value, String> {
    if items.is_empty() || items.len() > MAX_EVIDENCE {
        return Err(format!(
            "evidence has {} items; it needs 1 to {MAX_EVIDENCE}",
            items.len()
        ));
    }
    let mut out = Vec::with_capacity(items.len());
    for (n, item) in items.iter().enumerate() {
        if !EVIDENCE_KINDS.contains(&item.kind.as_str()) {
            return Err(format!(
                "evidence[{n}].kind is `{}`; it must be one of {}",
                item.kind,
                EVIDENCE_KINDS.join(", ")
            ));
        }
        let reference = item.reference.trim();
        if reference.is_empty() || reference.len() > MAX_REF {
            return Err(format!("evidence[{n}].ref must be 1 to {MAX_REF} bytes"));
        }
        out.push(serde_json::json!({"kind": item.kind, "ref": reference}));
    }
    Ok(Value::Array(out))
}

fn cause(doc: &FindingDoc, repo: &Path) -> Result<(Option<String>, Option<String>), String> {
    let confirmed = optional("confirmed_cause", doc.confirmed_cause.as_deref())?;
    let part = match doc.owning_part.as_deref().filter(|p| !p.trim().is_empty()) {
        Some(part) => Some(owning_part(part.trim(), repo)?),
        None => None,
    };
    match (doc.cause_established, &confirmed, &part) {
        (true, None, _) => Err("cause_established is true but confirmed_cause is missing".to_owned()),
        (true, _, None) if doc.kind == "code_defect" => Err(
            "cause_established is true for a code_defect but owning_part is missing".to_owned(),
        ),
        (false, Some(_), _) => Err(
            "cause_established is false but confirmed_cause is set; leave it null when the cause was not established"
                .to_owned(),
        ),
        _ => Ok((confirmed, part)),
    }
}

fn followup(n: usize, doc: &FollowupDoc, repo: &Path) -> Result<FollowupDraft, String> {
    let at = |field: &str| format!("followups[{n}].{field}");
    if !FOLLOWUP_KINDS.contains(&doc.kind.as_str()) {
        return Err(format!(
            "{} is `{}`; it must be one of {}",
            at("kind"),
            doc.kind,
            FOLLOWUP_KINDS.join(", ")
        ));
    }
    let title = text(&at("title"), &doc.title)?;
    let length = title.chars().count();
    if length > MAX_TITLE {
        return Err(format!(
            "{} is {length} characters; at most {MAX_TITLE} are kept",
            at("title")
        ));
    }
    let part = match doc.owning_part.as_deref().map(str::trim) {
        Some(part) if !part.is_empty() => {
            Some(owning_part(part, repo).map_err(|e| format!("followups[{n}]: {e}"))?)
        }
        _ => None,
    };
    Ok(FollowupDraft {
        kind: doc.kind.clone(),
        title,
        body: text(&at("body"), &doc.body)?,
        owning_part: part,
        same_as: doc.same_as,
    })
}

fn followups(docs: &[FollowupDoc], repo: &Path) -> Result<Vec<FollowupDraft>, String> {
    if docs.len() > MAX_FOLLOWUPS {
        return Err(format!(
            "followups has {} entries; at most {MAX_FOLLOWUPS} are kept",
            docs.len()
        ));
    }
    docs.iter()
        .enumerate()
        .map(|(n, doc)| followup(n, doc, repo))
        .collect()
}

pub(crate) fn validate(bytes: &[u8], repo: &Path) -> Result<Validated, String> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(format!(
            "{FINDING_FILE} is {} bytes; at most {MAX_FILE_BYTES} are read",
            bytes.len()
        ));
    }
    let doc: FindingDoc = serde_json::from_slice(bytes).map_err(|e| {
        format!(
            "{FINDING_FILE} is not a valid finding at line {}, column {}: {e}",
            e.line(),
            e.column()
        )
    })?;
    if !KINDS.contains(&doc.kind.as_str()) {
        return Err(format!(
            "kind is `{}`; it must be one of {}",
            doc.kind,
            KINDS.join(", ")
        ));
    }
    let (confirmed_cause, owning_part) = cause(&doc, repo)?;
    let followups = followups(&doc.followups, repo)?;
    let questions = lines(
        "open_questions",
        &doc.open_questions,
        MAX_QUESTIONS,
        MAX_QUESTION,
    )?;
    let ruled_out = lines(
        "ruled_out",
        &doc.ruled_out,
        MAX_RULED_OUT,
        MAX_RULED_OUT_TEXT,
    )?;
    let answers = answers(&doc.answered_questions)?;
    let finding = NewFinding {
        symptom: text("symptom", &doc.symptom)?,
        suspected_cause: suspected(&doc, confirmed_cause.as_deref())?,
        confirmed_cause,
        cause_established: doc.cause_established,
        owning_part,
        kind: doc.kind,
        remedy: text("remedy", &doc.remedy)?,
        evidence: evidence(&doc.evidence)?,
    };
    Ok(Validated {
        finding,
        followups,
        questions,
        answers,
        ruled_out,
    })
}

pub(crate) fn as_json(validated: &Validated) -> Value {
    let finding = &validated.finding;
    let followups: Vec<Value> = validated
        .followups
        .iter()
        .map(|f| {
            serde_json::json!({
                "kind": f.kind,
                "title": f.title,
                "body": f.body,
                "owning_part": f.owning_part,
                "same_as": f.same_as,
            })
        })
        .collect();
    let answers: Vec<Value> = validated
        .answers
        .iter()
        .map(|a| serde_json::json!({"id": a.id, "answer": a.answer}))
        .collect();
    serde_json::json!({
        "symptom": finding.symptom,
        "suspected_cause": finding.suspected_cause,
        "confirmed_cause": finding.confirmed_cause,
        "cause_established": finding.cause_established,
        "owning_part": finding.owning_part,
        "kind": finding.kind,
        "remedy": finding.remedy,
        "evidence": finding.evidence,
        "followups": followups,
        "open_questions": validated.questions,
        "answered_questions": answers,
        "ruled_out": validated.ruled_out,
    })
}
