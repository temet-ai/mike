use super::{SettingApplies, SettingKind, SettingMeta, SettingScope};

pub const LEARNING_PROMOTE_ENABLED_KEY: &str = "learning_promote.enabled";
pub const LEARNING_AUDIT_ENABLED_KEY: &str = "learning_audit.enabled";
pub const LESSONS_COMMIT_ENABLED_KEY: &str = "lessons_commit.enabled";
pub const USAGE_AUDIT_ENABLED_KEY: &str = "usage_audit.enabled";
pub const LESSON_RELATIONS_ENABLED_KEY: &str = "lesson_relations_job.enabled";
pub const DECISIONS_LOOP_ENABLED_KEY: &str = "decisions_loop.enabled";
pub const KIT_REVIEWS_ENABLED_KEY: &str = "kit_reviews.enabled";
pub const DECISION_MODEL_ENABLED_KEY: &str = "decision_model.enabled";

pub fn enabled_entry(
    key: &'static str,
    label: &'static str,
    description: &'static str,
) -> SettingMeta {
    SettingMeta {
        key,
        group: "Scheduled jobs",
        kind: SettingKind::Bool,
        scope: SettingScope::Global,
        applies: SettingApplies::NextCycle,
        default: serde_json::Value::Bool(true),
        label,
        description,
        min_i64: None,
        max_i64: None,
        min_f64: None,
        max_f64: None,
        max_len: None,
        enum_variants: None,
    }
}

pub fn enabled_entry_off_by_default(
    key: &'static str,
    label: &'static str,
    description: &'static str,
) -> SettingMeta {
    SettingMeta {
        default: serde_json::Value::Bool(false),
        ..enabled_entry(key, label, description)
    }
}

pub fn entries() -> Vec<SettingMeta> {
    vec![
        enabled_entry(
            LEARNING_PROMOTE_ENABLED_KEY,
            "Promote lessons into project skills",
            "Hourly at :30, from 20:30 to 03:30 UTC, run scripts/learning-promote, a shell \
            wrapper for `mike learning promote`, from the checkout this proxy was started \
            in. It decides how each accepted lesson reaches its project, writes the standing \
            lessons to .claude/rules/mike-lessons.md and skills into the project checkouts \
            on this machine, so each machine runs its own. It makes no LLM call and sends \
            nothing off the machine. Read on every check, once a minute; a run already \
            under way finishes.",
        ),
        enabled_entry(
            LEARNING_AUDIT_ENABLED_KEY,
            "Weekly learning audit",
            "On Mondays, once, between 01:00 and 06:59 UTC, run scripts/learning-audit \
            --weekly --sync, a shell wrapper for `mike learning-audit`, from the checkout \
            this proxy was started in. It audits the preceding complete week with \
            read-only queries and writes the report under artifacts/learning-audit. One \
            machine per database runs it (the job lease). It makes no LLM call and sends \
            nothing off the machine. Read on every check, once a minute; a run already \
            under way finishes.",
        ),
        enabled_entry(
            LESSONS_COMMIT_ENABLED_KEY,
            "Commit synced lesson files",
            "Daily, once between 01:30 and 03:59 UTC (03:30 in Johannesburg), run \
            scripts/lessons-commit from the checkout this proxy was started in. It commits \
            the files under .claude/lessons that the knowledge collector wrote, only on \
            main and only while no other git operation is in progress. It never fetches or \
            pushes and makes no LLM call, so each machine runs its own. Read on every \
            check, once a minute; a run already under way finishes.",
        ),
        enabled_entry(
            USAGE_AUDIT_ENABLED_KEY,
            "Weekly usage audit",
            "On Sundays, once, between 06:00 and 10:59 UTC (08:00 in Johannesburg), run \
            scripts/usage-audit.sh from the checkout this proxy was started in. It reads the \
            capture database, writes a report under ~/.local/state/mike-audit and raises an \
            alarm (exit code 1, shown as the job's detail, not as a failure) when the cache \
            re-write rate, context size, dead steering rules or evaluation metrics look \
            wrong. One machine per database runs it (the job lease). It makes no LLM call \
            and sends nothing off the machine. Read on every check, once a minute; a run \
            already under way finishes.",
        ),
        enabled_entry(
            LESSON_RELATIONS_ENABLED_KEY,
            "Nightly lesson relation detector",
            "Daily, once between 22:00 and 23:59 UTC, run scripts/lesson-relations from the \
            checkout this proxy was started in. It runs `mike detect-lesson-relations`, which \
            sends pairs of lesson texts to the proposer and adjudicator models set under \
            Lesson relations, and only when lesson_relations.enabled is on. The nightly \
            lesson consolidation then retires the older lesson of each contradiction the \
            adjudicator agreed with. One machine per database runs it (the job lease). Read \
            on every check, once a minute; a run already under way finishes.",
        ),
        enabled_entry(
            DECISIONS_LOOP_ENABLED_KEY,
            "Decisions loop",
            "Every hour, at any hour, run scripts/decisions-loop, which scores the \
            decision points against their labels when no run finished in the last 24 hours \
            and files a finding on the jev-decisions thread for a point below its bar. It \
            reads and writes the capture database only and makes no model call. One machine \
            per database runs it (the job lease). Read on every check, once a minute.",
        ),
        enabled_entry(
            DECISION_MODEL_ENABLED_KEY,
            "Train the decision model",
            "Hourly, day and night, run `mike decisions train`. Only the machine that serves \
            mike's own decision models does anything. When there are 60 new outcomes it trains \
            the larger model on them and scores it beside the one before on cases neither has \
            seen. Then the larger model answers past questions for the small one, the reader, \
            which is trained and put live; that also happens every four hours without new \
            outcomes. An interrupted training goes on in the next hour. It sends nothing off the \
            machine. Read on every check, once a minute; a run already under way finishes.",
        ),
        enabled_entry_off_by_default(
            KIT_REVIEWS_ENABLED_KEY,
            "Daily kit reviews",
            "Daily, once between 02:15 and 04:59 UTC, run scripts/kit-reviews from the \
            checkout this proxy was started in. It updates the ask-kit kits on this machine \
            and the others, labels new lookups, and starts one Claude Code session (claude -p, \
            Opus at medium effort, through this proxy) for each of three kits: any with a fix \
            still unmerged, the one with the most signals, then those reviewed longest ago. \
            Each session works in a new git worktree of that kit's repository, tests its fix and \
            merges it to that repository's default branch; the kits are then updated on every \
            machine again. Each session sends the kit's journal text, which holds the \
            questions sessions asked, to Anthropic, and the labelling step sends them to the \
            model ask-kit is configured with. The machine whose ask-kit config names the other \
            machines runs it. Off by default. Read on every check, once a minute; a run already under \
            way finishes.",
        ),
    ]
}
