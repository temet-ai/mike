use super::listing::Listing;
use super::report::Report;

const BASE: &str = "crates/mike-base/src/";
const FEATURES: &str = "crates/mike-features/src/";
const LESSONS: &str = "crates/mike-lessons/src/";
const LAUNCH: &str = "crates/mike-launch/src/";
const FLEET: &str = "crates/mike-fleet/src/";

const REQUIRED: [(&str, &str); 51] = [
    (BASE, "state_store/session/mod.rs MEMOS"),
    (BASE, "state_store/worker.rs WORKER_MEMOS"),
    (BASE, "state_store/queue.rs QUEUE"),
    (BASE, "llm/health.rs HEALTH"),
    (BASE, "llm/outage.rs TRACKER"),
    (BASE, "llm/outage.rs PENDING"),
    (BASE, "llm/claude/limit.rs GATE"),
    (BASE, "llm/backoff.rs GLOBAL"),
    (BASE, "llm/decisions/breaker.rs SHARED"),
    (BASE, "llm/side_call.rs Link.breaker"),
    (BASE, "llm/side_call.rs SideCallChain.fallback_calls"),
    (BASE, "analysis/rerank/runtime.rs Runtime.breaker"),
    (BASE, "llm/link_state.rs LINKS"),
    (BASE, "llm/limiter/persist.rs WINDOWS"),
    (BASE, "lesson_cache/scores.rs SCORES"),
    (BASE, "lesson_cache/snapshot.rs CLIENT_SERVED"),
    (BASE, "lesson_cache/snapshot.rs PROXY_GIVEN"),
    (BASE, "lesson_cache/holdings.rs SessionHoldings"),
    (BASE, "client_stages.rs DECLARED"),
    (BASE, "held_blocks/mod.rs EPOCHS"),
    (BASE, "held_blocks/sent.rs SENT"),
    (BASE, "held_blocks/request_ref.rs BOUND"),
    (BASE, "change_feed/mod.rs FeedState.sessions"),
    (
        BASE,
        "store/persistence/change_record/identity.rs Identities",
    ),
    (BASE, "llm/decisions/proposal_queue.rs GUESSES"),
    (BASE, "mailbox_served.rs MAILBOX_SERVED"),
    (FEATURES, "steerer/fleet/context.rs DebounceLedger"),
    (FEATURES, "repeated_notices/memory.rs SEEN_BY_SESSION"),
    (FEATURES, "injection/mod.rs InjectionGate"),
    (FEATURES, "filter/replay/mod.rs ReplayRegistry"),
    (FEATURES, "injected_replay/mod.rs InjectedBlockRegistry"),
    (FEATURES, "steerer/prod_point/cache.rs SHARED"),
    (FEATURES, "steerer/prod_point/cache.rs NudgeCache"),
    (FEATURES, "steerer/guard/label_prod.rs ANSWERS"),
    (FEATURES, "api/eval/prelabel.rs PRELABELS"),
    (FEATURES, "dossier/probe_point/mod.rs VERDICTS"),
    (FEATURES, "dossier/directive_point/mod.rs MEMO"),
    (
        FEATURES,
        "store/persistence/turn_facts/classify_memo.rs ClassifiedSessionsMemo",
    ),
    (LESSONS, "judge_worker/supply_verdict/deferred.rs DEFERRED"),
    (LESSONS, "lesson_proposer/replay.rs PROD_ANSWERS"),
    (LESSONS, "lesson_proposer/purpose_pick.rs VERDICTS"),
    (LESSONS, "reminders/supply_floor/mod.rs HELD"),
    (LESSONS, "recall_injector/recall_topics/mod.rs RecallTopics"),
    (
        LAUNCH,
        "api/workspace/briefing/deliveries.rs RosterDeliveries",
    ),
    (LAUNCH, "launch/seat_fact.rs FACTS"),
    (LAUNCH, "roster_worker/mod.rs Worker.backoff"),
    (FLEET, "change_record/watch/skip.rs IgnoreCache.ignored"),
    (FLEET, "change_record/watch/supervisor.rs Supervisor.roots"),
    (
        "crates/mike-knowledge/src/",
        "rerank_nightly/once.rs FINISHED_WINDOW",
    ),
    (
        "crates/mike/src/",
        "api/handlers/project_merge_suggest.rs MEMORY",
    ),
    ("crates/mike/src/", "wright/watch/logs_jev.rs MEMO"),
];

pub fn check(listing: &Listing, report: &mut Report) {
    for (prefix, entry) in REQUIRED {
        let (path, name) = entry.split_once(' ').unwrap_or((entry, ""));
        let file = format!("{prefix}{path}");
        let listed = listing
            .store
            .iter()
            .any(|store| store.file == file && store.name == name);
        if !listed {
            report.missing(format!("{file} {name}"));
        }
    }
}
