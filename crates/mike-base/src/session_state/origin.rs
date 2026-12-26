use uuid::Uuid;

use super::kind::{Entrypoint, KindRule, is_ask_kit_cwd, is_stage_cwd};

const TEMET_FOLDER: &str = "/.temet/";
const TEMET_WORK_STATE_FOLDER: &str = "/.local/state/temet-work/";
const LABEL_PROMPT: &str = "Label a new issue of a software project";
const SUMMARY_PROMPT: &str = "Summarize the work done so far on issue #";
const WRIGHT_JOB_PREFIX: &str = "wright_";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts-export",
    ts(export_to = "../../frontend/src/lib/api/generated/")
)]
#[serde(rename_all = "snake_case")]
pub enum Launcher {
    Person,
    MikeSpawn,
    MikeFleet,
    TemetHerdr,
    TemetWork,
    AskKit,
    MikeJob,
    OtherProgram,
}

impl Launcher {
    pub const ALL: [Launcher; 8] = [
        Launcher::Person,
        Launcher::MikeSpawn,
        Launcher::MikeFleet,
        Launcher::TemetHerdr,
        Launcher::TemetWork,
        Launcher::AskKit,
        Launcher::MikeJob,
        Launcher::OtherProgram,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Launcher::Person => "person",
            Launcher::MikeSpawn => "mike_spawn",
            Launcher::MikeFleet => "mike_fleet",
            Launcher::TemetHerdr => "temet_herdr",
            Launcher::TemetWork => "temet_work",
            Launcher::AskKit => "ask_kit",
            Launcher::MikeJob => "mike_job",
            Launcher::OtherProgram => "other_program",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Launcher::Person => "a person",
            Launcher::MikeSpawn => "mike spawn",
            Launcher::MikeFleet => "a mike fleet",
            Launcher::TemetHerdr => "TemeT",
            Launcher::TemetWork => "temet-work",
            Launcher::AskKit => "ask-kit",
            Launcher::MikeJob => "a mike job",
            Launcher::OtherProgram => "another program",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.as_str() == text)
    }
}

fn short(session: Uuid) -> String {
    session.to_string().chars().take(8).collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts-export", derive(ts_rs::TS))]
#[cfg_attr(
    feature = "ts-export",
    ts(export_to = "../../frontend/src/lib/api/generated/", optional_fields)
)]
#[serde(default)]
pub struct LaunchedFor {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seat: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(type = "number"))]
    pub launch_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-export", ts(type = "string"))]
    pub asker: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
}

impl LaunchedFor {
    pub fn of_stored(stored: Option<&serde_json::Value>) -> Self {
        stored
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default()
    }

    pub fn to_stored(&self) -> Option<serde_json::Value> {
        (*self != Self::default())
            .then(|| serde_json::to_value(self).ok())
            .flatten()
    }

    pub fn phrase(&self) -> Option<String> {
        let mut words: Vec<String> = Vec::new();
        words.extend(self.job.clone());
        words.extend(self.short_issue().map(str::to_owned));
        words.extend(self.step.clone());
        words.extend(self.stage.clone());
        words.extend(self.role.as_deref().map(|role| format!("({role})")));
        words.extend(self.purpose.clone());
        words.extend(self.program.clone());
        words.extend(self.run_id.as_deref().map(|run| format!("run {run}")));
        words.extend(self.seat.as_deref().map(|seat| format!("seat {seat}")));
        words.extend(self.asker.map(|asker| format!("session {}", short(asker))));
        words.extend(self.kit.as_deref().map(|kit| format!("through {kit}")));
        (!words.is_empty()).then(|| words.join(" "))
    }

    fn short_issue(&self) -> Option<&str> {
        let issue = self.issue.as_deref()?;
        Some(issue.rsplit('/').next().unwrap_or(issue))
    }

    fn set(&mut self, key: &str, value: &str) {
        let text = || Some(value.to_owned());
        match key {
            "issue" => self.issue = text(),
            "step" => self.step = text(),
            "stage" => self.stage = text(),
            "role" => self.role = text(),
            "purpose" => self.purpose = text(),
            "run" | "run_id" => self.run_id = text(),
            "seat" => self.seat = text(),
            "launch" | "launch_id" => self.launch_id = value.parse().ok(),
            "asker" => self.asker = value.parse().ok(),
            "kit" => self.kit = text(),
            "ask" => self.ask = text(),
            "job" => self.job = text(),
            "program" => self.program = text(),
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OriginRule {
    Header,
    Launch,
    Wright,
    AskKitCwd,
    TemetCwd,
    Prompt,
    EntrypointSdk,
    EntrypointCli,
    None,
}

impl OriginRule {
    pub const ALL: [OriginRule; 9] = [
        OriginRule::Header,
        OriginRule::Launch,
        OriginRule::Wright,
        OriginRule::AskKitCwd,
        OriginRule::TemetCwd,
        OriginRule::Prompt,
        OriginRule::EntrypointSdk,
        OriginRule::EntrypointCli,
        OriginRule::None,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            OriginRule::Header => "header",
            OriginRule::Launch => "launch",
            OriginRule::Wright => "wright",
            OriginRule::AskKitCwd => "ask_kit_cwd",
            OriginRule::TemetCwd => "temet_cwd",
            OriginRule::Prompt => "prompt",
            OriginRule::EntrypointSdk => "entrypoint_sdk",
            OriginRule::EntrypointCli => "entrypoint_cli",
            OriginRule::None => "none",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|rule| rule.as_str() == text)
    }

    pub fn rank(self) -> u8 {
        match self {
            OriginRule::Header => 9,
            OriginRule::Launch => 8,
            OriginRule::Wright => 7,
            OriginRule::AskKitCwd => 6,
            OriginRule::TemetCwd => 5,
            OriginRule::Prompt => 4,
            OriginRule::EntrypointSdk => 3,
            OriginRule::EntrypointCli => 2,
            OriginRule::None => 1,
        }
    }

    pub fn supersedes(self, stored: Option<OriginRule>) -> bool {
        stored.is_none_or(|old| self.rank() > old.rank())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchRow {
    pub launch_id: Option<i64>,
    pub run_id: Option<String>,
    pub seat: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrightRun {
    pub run_id: i64,
    pub mode: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OriginEvidence {
    pub header: Option<(Launcher, LaunchedFor)>,
    pub launch: Option<LaunchRow>,
    pub wright: Option<WrightRun>,
    pub cwd: Option<String>,
    pub first_prompt: Option<String>,
    pub entrypoint: Option<Entrypoint>,
}

pub fn parse_header(value: &str, request_session: Uuid) -> Option<(Launcher, LaunchedFor)> {
    let mut name = None;
    let mut session = None;
    let mut launched_for = LaunchedFor::default();
    for (key, value) in value.split(';').filter_map(|pair| pair.split_once('=')) {
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match key.trim() {
            "launcher" => name = Some(value),
            "session" => session = Some(value),
            key => launched_for.set(key, value),
        }
    }
    let name = name?;
    let launcher = Launcher::parse(name);
    let own = match session {
        Some(session) => session.parse::<Uuid>().ok() == Some(request_session),
        None => launcher == Some(Launcher::AskKit),
    };
    if !own {
        return None;
    }
    let launcher = launcher.unwrap_or_else(|| {
        launched_for.program = Some(name.to_owned());
        Launcher::OtherProgram
    });
    Some((launcher, launched_for))
}

const DRIVERS: [Launcher; 3] = [Launcher::MikeJob, Launcher::AskKit, Launcher::OtherProgram];

pub fn is_driven_by(launcher: Launcher) -> bool {
    DRIVERS.contains(&launcher)
}

pub fn drives_the_process(header: Option<&str>, session: Uuid) -> bool {
    header
        .and_then(|value| parse_header(value, session))
        .is_some_and(|(launcher, _)| is_driven_by(launcher))
}

pub fn classify(evidence: &OriginEvidence) -> Option<(Launcher, LaunchedFor, OriginRule)> {
    if let Some((launcher, launched_for)) = evidence.header.clone() {
        let started_by_program = evidence.entrypoint.is_some_and(Entrypoint::is_a_programs);
        let launcher = if launcher == Launcher::Person && started_by_program {
            Launcher::OtherProgram
        } else {
            launcher
        };
        return Some((launcher, launched_for, OriginRule::Header));
    }
    of_rows(evidence)
        .or_else(|| of_cwd(evidence.cwd.as_deref()?))
        .or_else(|| of_prompt(evidence.first_prompt.as_deref()?))
        .or_else(|| of_entrypoint(evidence.entrypoint?))
}

fn of_rows(evidence: &OriginEvidence) -> Option<(Launcher, LaunchedFor, OriginRule)> {
    if let Some(launch) = &evidence.launch {
        let run_id = launch.run_id.clone().filter(|run| !run.trim().is_empty());
        let found = if run_id.is_some() {
            let launched_for = LaunchedFor {
                run_id,
                seat: launch.seat.clone(),
                ..LaunchedFor::default()
            };
            (Launcher::MikeFleet, launched_for)
        } else {
            let launched_for = LaunchedFor {
                launch_id: launch.launch_id,
                ..LaunchedFor::default()
            };
            (Launcher::MikeSpawn, launched_for)
        };
        return Some((found.0, found.1, OriginRule::Launch));
    }
    let wright = evidence.wright.as_ref()?;
    let launched_for = LaunchedFor {
        job: Some(wright_job(&wright.mode)),
        run_id: Some(wright.run_id.to_string()),
        ..LaunchedFor::default()
    };
    Some((Launcher::MikeJob, launched_for, OriginRule::Wright))
}

pub fn wright_job(mode: &str) -> String {
    format!("{WRIGHT_JOB_PREFIX}{mode}")
}

fn of_cwd(cwd: &str) -> Option<(Launcher, LaunchedFor, OriginRule)> {
    let folder = format!("{}/", cwd.trim_end_matches('/'));
    let (launcher, rule) = if is_ask_kit_cwd(cwd) {
        (Launcher::AskKit, OriginRule::AskKitCwd)
    } else if folder.contains(TEMET_FOLDER) {
        (Launcher::TemetHerdr, OriginRule::TemetCwd)
    } else if folder.contains(TEMET_WORK_STATE_FOLDER) || is_stage_cwd(cwd) {
        (Launcher::TemetWork, OriginRule::TemetCwd)
    } else {
        return None;
    };
    Some((launcher, LaunchedFor::default(), rule))
}

fn of_prompt(prompt: &str) -> Option<(Launcher, LaunchedFor, OriginRule)> {
    let prompt = prompt.trim_start();
    let purpose = if prompt.starts_with(LABEL_PROMPT) {
        "label"
    } else if prompt.starts_with(SUMMARY_PROMPT) {
        "summary"
    } else {
        return None;
    };
    let launched_for = LaunchedFor {
        purpose: Some(purpose.to_owned()),
        ..LaunchedFor::default()
    };
    Some((Launcher::TemetHerdr, launched_for, OriginRule::Prompt))
}

fn of_entrypoint(entrypoint: Entrypoint) -> Option<(Launcher, LaunchedFor, OriginRule)> {
    let (launcher, rule) = match entrypoint {
        Entrypoint::Sdk => (Launcher::OtherProgram, OriginRule::EntrypointSdk),
        Entrypoint::AskKit => (Launcher::AskKit, OriginRule::EntrypointSdk),
        Entrypoint::Cli => (Launcher::Person, OriginRule::EntrypointCli),
    };
    Some((launcher, LaunchedFor::default(), rule))
}

pub fn entrypoint_of_kind_rule(rule: Option<KindRule>) -> Option<Entrypoint> {
    match rule? {
        KindRule::EntrypointSdk => Some(Entrypoint::Sdk),
        KindRule::EntrypointCli | KindRule::LaunchPlain | KindRule::Flow => Some(Entrypoint::Cli),
        _ => None,
    }
}

#[cfg(test)]
#[path = "origin_tests.rs"]
mod tests;
