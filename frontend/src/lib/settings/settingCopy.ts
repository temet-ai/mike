/**
 * One-line descriptions for settings whose server text runs to a paragraph. The row shows
 * `description`; `hint` goes into the info tooltip beside the setting name.
 * Times are South African Standard Time (SAST, UTC+2).
 */
export interface SettingCopy {
	/** Replaces the server's label, for one that names a clock zone other than SAST. */
	label?: string;
	description: string;
	hint?: string;
}

const BUDGET_SHARE_HINT =
	'Each limit above is split by these shares. Inside its share a worker is never refused because another worker used more; past it, a worker draws only on the unreserved pool (what the shares leave out of 100). Shares totalling over 100 are scaled down.';

export const SETTING_COPY: Record<string, SettingCopy> = {
	'steerer.quiescence_minutes': {
		description:
			'Idle minutes a steerer waits before it checks a session, when it sets no time of its own.',
		hint: 'Only steerers whose config sets quiescence_after_secs are checked. A value of 0 there uses this default.'
	},
	'judge_worker.model': {
		description: 'Model that judges each closed turn. Blank uses the steerer default model.',
		hint: 'An OpenRouter model, or codex/<model> to use the local Codex login. It must support structured output.'
	},
	'judge_worker.system_prompt': {
		description:
			'The instructions the turn judge follows, including every label it can return.',
		hint: 'A label removed from this text can no longer be produced. A changed prompt is stamped on each judgement as an id plus the first 12 characters of its sha256. Reset to default restores the built-in instructions.'
	},
	'session_judge.model': {
		description:
			'Model that judges each finished session. Changing it makes judged sessions eligible again.',
		hint: 'An OpenRouter model, or codex/<model> to use the local Codex login. It must support structured output; Anthropic models on OpenRouter reject that request, so pick an OpenAI or Google model.'
	},
	'session_judge.system_prompt': {
		description:
			'The session judge instructions: outcome labels, score bands and the overview shape.',
		hint: 'Cannot be blank. Reset to default restores the built-in instructions.'
	},
	'session_judge.max_chars_per_turn': {
		description:
			'Characters of each turn’s answer sent to the session judge, kept from the end. 0 sends all.',
		hint: 'A session with many long turns can otherwise send hundreds of thousands of characters in one call. The practical range is 500 to 100,000.'
	},
	'lesson_outcome.retire_floor': {
		description:
			'A lesson followed in a smaller share of the sessions it was supplied to is retired from supply.',
		hint: 'Checked in the nightly consolidation. A retired lesson stays searchable and keeps its source corrections.'
	},
	mailbox_reject_send_to_ended_session: {
		description: 'Refuse a message to a session whose workspace registration has ended (409).',
		hint: 'A recipient whose lease lapsed without ending, or that never registered, still queues normally.'
	},
	launch_backend: {
		description:
			'Where mike spawn opens a session’s terminal when the caller’s own terminal does not decide it.',
		hint: 'herdr-core is the Herdr desktop app. none means not chosen yet: every launch refuses until setup’s terminal step or MIKE_LAUNCH_BACKEND picks one.'
	},
	launch_backend_follow_caller: {
		description:
			'Open a spawned session in the terminal the caller runs in, else the backend above.',
		hint: 'Callers it recognises: a Herdr app terminal, an old herdr pane, tmux. Off, the backend above is always used.'
	},
	launch_auto_trust: {
		description:
			'Mark the folder trusted in ~/.claude.json before launch, so no trust dialog swallows the prompt.',
		hint: '--no-trust on the verb refuses an untrusted folder instead.'
	},
	'health.llm_failures_degrade_status': {
		description: 'Repeated LLM failures turn /api/health from ok to degraded.',
		hint: 'Off by default, so a scoring worker out of credit does not turn the status amber. The forward sidecar treats ok and degraded alike, so this never diverts traffic. The failure count stays visible either way.'
	},
	'llm.reasoning_effort': {
		description:
			'Thinking effort for background LLM workers. none is right: they return one short verdict.',
		hint: 'Thinking tokens are billed like output, and the thinking text is never shown anywhere. A role can override this with its own setting.'
	},
	'llm.max_output_tokens': {
		description: 'Most output tokens one background LLM call may generate. A role can override it.',
		hint: 'Verdicts are short, so this is a ceiling against a model that rambles and is billed in full.'
	},
	'llm.rate_limit_per_minute': {
		description: 'Most OpenRouter calls all background workers together may make in one minute.',
		hint: 'Stops a burst, such as a large backlog judged at once, from becoming a large bill.'
	},
	'llm.ceiling_max_calls': {
		description:
			'Most OpenRouter calls all background workers together may make in the ceiling window.',
		hint: 'Further calls are refused until the oldest call leaves the window. This catches a steady drip that stays under the per-minute limit.'
	},
	'llm.ceiling_window_secs': {
		description:
			'Length in seconds of the rolling window the call ceiling counts over. 3600 is one hour.'
	},
	'llm.daily_spend_ceiling_usd': {
		description:
			'Most all background workers may spend in one calendar day, in USD. 0 means no limit.',
		hint: 'Measured from the recorded cost of their OpenRouter calls. Past it, calls are refused until the day rolls over.'
	},
	'llm.spend_alert_fraction': {
		description: 'Share of the daily ceiling at which /api/health starts warning. 0.75 is 75%.'
	},
	'llm.record_usage': {
		description:
			'Record the cost of each background LLM call. Off also disables the daily ceiling and alert.',
		hint: 'Turning it off does not stop the calls or save money; it only stops mike tracking what they cost.'
	},
	'steerer.reasoning_effort': {
		description:
			'Thinking effort for the steerer’s calls. inherit uses the shared LLM spend setting.'
	},
	'steerer.max_output_tokens': {
		description: 'Most output tokens one steerer call may generate. 0 uses the shared limit.'
	},
	'steerer.retain_pass_verdicts': {
		description: 'Keep verdicts that found nothing to correct, so the record holds every check.',
		hint: 'Uses more storage.'
	},
	'steerer.session_note_limit': {
		description:
			'Most steering notes one session receives in the window below, from all steerers and the turn guard.',
		hint: 'The first note needs a need of medium or high; every later one needs high. At the limit no note is sent and no judge is called for that session until the window moves on.'
	},
	'steerer.verifier.input_budget': {
		description: 'How much of the session the verifier sends to its model.',
		hint: 'verifier-input-v1 caps each part and lists older tool calls as counts; v1-wide doubles most caps; uncapped sends everything and costs about fifteen times more per call. It only narrows what the enabled verifier sends.'
	},
	'steerer.intake_criteria.input_budget': {
		description:
			'How much of the operator’s ask history the acceptance criteria author sends to its model.',
		hint: 'intake-criteria-input-v1 caps each ask, the list of asks and the project path, and says how many earlier asks it left out; uncapped sends every ask whole and costs more on a long session. It only narrows what the enabled author sends.'
	},
	'session_judge.reasoning_effort': {
		description:
			'Thinking effort for the session judge’s calls. inherit uses the shared LLM spend setting.'
	},
	'session_judge.max_output_tokens': {
		description: 'Most output tokens one session judge call may generate. 0 uses the shared limit.'
	},
	'judge_worker.reasoning_effort': {
		description:
			'Thinking effort for the turn judge’s calls. inherit uses the shared LLM spend setting.'
	},
	'judge_worker.max_output_tokens': {
		description: 'Most output tokens one turn judge call may generate. 0 uses the shared limit.'
	},
	'llm.budget.steerer.share_pct': {
		description: 'Guaranteed share for the steerer.',
		hint: BUDGET_SHARE_HINT
	},
	'llm.budget.session_judge.share_pct': {
		description: 'Guaranteed share for the session judge.',
		hint: BUDGET_SHARE_HINT
	},
	'llm.budget.judge_worker.share_pct': {
		description: 'Guaranteed share for the turn judge.',
		hint: BUDGET_SHARE_HINT
	},
	'llm.budget.lesson_relations.share_pct': {
		description: 'Guaranteed share for the lesson relations detector.',
		hint: BUDGET_SHARE_HINT
	},
	'llm.budget.lesson_proposer.share_pct': {
		description: 'Guaranteed share for learning from corrections.',
		hint: BUDGET_SHARE_HINT
	},
	'llm.budget.eval.share_pct': {
		description:
			'Guaranteed share for offline evaluation runs and the turn guard’s shadow labeller.',
		hint: `${BUDGET_SHARE_HINT} At 0 evaluation uses only the unreserved pool; raise it for a measurement window and put it back afterwards.`
	},
	'llm.budget.decision.share_pct': {
		description: 'Guaranteed share for Jev decisions.',
		hint: `${BUDGET_SHARE_HINT} When the pool is gone, a decision point behaves as if decisions were off.`
	},
	'llm.budget.other.share_pct': {
		description:
			'Guaranteed share for other callers: operator assists, dry-runs and the correction classifier.',
		hint: BUDGET_SHARE_HINT
	},
	'llm.budget.side_call.share_pct': {
		description: 'Guaranteed share for side calls: roster bookkeeping and plain-words conditions.',
		hint: `${BUDGET_SHARE_HINT} At 0, with the other shares at 100 or more, every fallback is refused and side calls run on the local model alone. The spend ceiling counts only OpenRouter dollars; Claude and Codex use the call limits alone.`
	},
	'llm.provider': {
		description:
			'Send every backend LLM role to one provider’s models. per_role keeps each role’s own model.',
		hint: 'Roles: steerers, turn judge, session judge, lesson proposer, lesson relations. claude, codex and agy use the login on this machine, so no OpenRouter key is needed. A provider with no login shows as inert on the home page; mike does not fall back to another. Evaluation runs keep the model they test.'
	},
	'llm.local.url': {
		description: 'Base URL of a local OpenAI-compatible server. Empty means none.',
		hint: 'Examples: llama-server or Ollama at http://mac.local:8080/v1. Models written local/<name> go to {url}/chat/completions.'
	},
	'session_judge.max_attempts_per_day': {
		description: 'Most session judge calls one session may cost in 24 hours, per model and rubric.',
		hint: 'A session at the cap is skipped until its window rolls over, so a selection fault cannot become a call storm.'
	},
	'session_judge.live_bundle_id': {
		description: 'Evaluation bundle the session judge runs from. 0 keeps the legacy judge.',
		hint: 'Setting a bundle id promotes it: the judge then reads its model and rubric from that bundle.'
	},
	'turn_judge.live_bundle_id': {
		description: 'Evaluation bundle that writes every turn’s label. 0 keeps the previous judge.',
		hint: 'Setting a bundle id promotes it: the judge then reads model, prompt and input builder from the bundle, not from the turn judge settings.'
	},
	'turn_judge.immediate': {
		description: 'Judge a turn seconds after the operator’s next message, not on the next sweep.',
		hint: 'Needs a live bundle. It adds no calls but changes when turn text leaves the machine.'
	},
	'judge_lessons.model': {
		description:
			'Model that turns each judged correction into a lesson. Blank uses the session judge’s model.',
		hint: 'An OpenRouter model, or codex/<model> to use the local Codex login. It must support structured output.'
	},
	'lessons.shape.max_chars': {
		description:
			'Longest lesson injected as written. A longer one is held until rewritten as one rule.',
		hint: 'A lesson that opens with a status word, or names a session uuid or commit sha as its subject, is held the same way. The same limit applies to the rewrites.'
	},
	'judge_lessons.maintenance_max_per_day': {
		description:
			'Model calls per day for lesson maintenance: rewriting long lessons and choosing where each belongs.',
		hint: 'Counted apart from the corrections allowance, so a maintenance backlog never uses up calls for new corrections.'
	},
	'lessons.skills.max_per_project': {
		description:
			'Most skills mike writes into one project. The least-used learned skill is retired to make room.',
		hint: 'Least used means fewest loads in the last 30 days. If every existing skill is under a week old, the new one is held back.'
	},
	'learning_promote.enabled': {
		description:
			'Hourly at :30 from 22:30 to 05:30 SAST: turn accepted lessons into project rules and skills.',
		hint: 'Runs scripts/learning-promote (mike learning promote) from the checkout the proxy started in. It writes .claude/rules/mike-lessons.md and skills into project checkouts on this machine, makes no LLM call and sends nothing off the machine. Each machine runs its own.'
	},
	'learning_audit.enabled': {
		description: 'Mondays between 03:00 and 08:59 SAST: audit the previous week of learning.',
		hint: 'Runs scripts/learning-audit --weekly --sync with read-only queries and writes the report under artifacts/learning-audit. One machine per database runs it. No LLM call; nothing leaves the machine.'
	},
	'lessons_commit.enabled': {
		description:
			'Daily between 03:30 and 05:59 SAST: commit the lesson files the knowledge collector wrote.',
		hint: 'Runs scripts/lessons-commit. It commits .claude/lessons only on main and only while no other git operation is running. It never fetches or pushes, and makes no LLM call, so each machine runs its own.'
	},
	'usage_audit.enabled': {
		description:
			'Sundays between 08:00 and 12:59 SAST: audit cache re-writes, context size and dead steering rules.',
		hint: 'Runs scripts/usage-audit.sh against the capture database and writes a report under ~/.local/state/mike-audit. An alarm (exit code 1) shows as the job’s detail, not as a failure. One machine per database runs it. No LLM call; nothing leaves the machine.'
	},
	'lesson_relations_job.enabled': {
		description: 'Daily between 00:00 and 01:59 SAST: find contradictions between lessons.',
		hint: 'Runs scripts/lesson-relations (mike detect-lesson-relations), which sends pairs of lessons to the models set under Lesson relations, and only when lesson_relations.enabled is on. The nightly consolidation retires the older lesson of each confirmed contradiction. One machine per database runs it.'
	},
	'decisions_loop.enabled': {
		description:
			'Hourly: score the Jev decision points against their labels and file a finding for one below its bar.',
		hint: 'Runs scripts/decisions-loop when no run finished in the last 24 hours. Findings go to the jev-decisions thread. It reads and writes the capture database only and makes no model call. One machine per database runs it.'
	},
	'kit_reviews.enabled': {
		description:
			'Daily between 04:15 and 06:59 SAST: review the three ask-kit kits with the most open questions.',
		hint: 'Runs scripts/kit-reviews. It updates the kits on this machine and the others, labels new lookups, and starts one Claude Code session (Sonnet, through this proxy) per kit in a new git worktree that commits and never pushes. Each session sends the kit’s journal text, which holds the questions sessions asked, to Anthropic. The machine whose ask-kit config names the other machines runs it. Off by default.'
	},
	'rerank.enabled': {
		description:
			'Reorder search results with a reranker model. On a timeout results keep their plain order.',
		hint: 'Each search sends the query and candidate passages to rerank.url. A URL on another machine needs semantic.allow_remote_embedding.'
	},
	'rerank.rescue_score': {
		description:
			'Reranker score at which a weak match stays in a reranked search. Raise it to drop more.',
		hint: 'Applies to a result whose embedding score is under the model’s floor, or that matches only some query words.'
	},
	'rerank.cold_timeout_ms': {
		description:
			'How long a search waits for a reranker that is loading its model before using plain order.',
		hint: 'A search never waits longer than this plus the reranker timeout.'
	},
	'work_registry.wake_mode': {
		description:
			'What happens when a session needs attention: log it, or log it and deliver it to the session.',
		hint: 'Cases: a result nobody received, a background job whose owner went quiet, an agent that landed its work and only polls, a main thread idle with open work. deliver sends it to the session’s mailbox, which wakes it.'
	},
	'semantic.allow_remote_embedding': {
		description:
			'Allow embedding calls to a server that is not on this machine. Off, no text leaves the machine.',
		hint: 'Off, every embed call (lesson matching, recall, knowledge, semantic context) is refused unless the embedding URL is loopback. On, text goes to whatever embedding.url names.'
	},
	'knowledge_embedding.interval_secs': {
		description:
			'Seconds the knowledge embedder rests between sweeps. Lower it to embed a backlog faster.',
		hint: 'A sweep reads only sources that changed since they were last embedded, so an idle sweep costs one index lookup.'
	},
	'search.ranking.semantic_floor': {
		description:
			'Meaning matches scoring below this are ignored. Empty uses the embedding model’s floor.',
		hint: 'The overnight tuner may change it when rerank.tuning.enabled is on.'
	},
	'search.ranking.semantic_window': {
		description:
			'Meaning matches this far below the best one are ignored. Empty uses the model’s window.',
		hint: 'The overnight tuner may change it when rerank.tuning.enabled is on.'
	},
	'search.ranking.kind_weights': {
		description:
			'JSON of result kind to weight, 0 to 5. A kind left out counts 1; seat material counts 0.5.',
		hint: 'seat is material written by fleet seats; it is never set above 0.9, so it stays below the operator’s own material. The overnight tuner may change it when rerank.tuning.enabled is on.'
	},
	'dossier.backstop_interval_secs': {
		description:
			'Longest the dossier builder goes without looking for turns that closed with no event.',
		hint: 'Covers idle reaps, aborts, a lagged event bus, and turn facts that are pending, stale or built by an older builder. It also looks once a built session has had time to settle.'
	},
	'dossier.session_settle_minutes': {
		description:
			'Quiet minutes before a turn with no next operator message is recorded as settled, not pending.',
		hint: 'Matches the idle-reap threshold, so settled means the same thing in both places.'
	},
	'dossier.entries.enabled': {
		description:
			'Derive the operator’s standing directives and the assistant’s promises from prompts and the work registry.',
		hint: 'Local only: no LLM call, nothing sent off the machine.'
	},
	'eval.alarm.label_band.enabled': {
		description:
			'Raise an alarm when the turn judge’s corrected-label band drifts. Off until a judge is promoted.',
		hint: 'Against stored labels the band measures recall, not change, so on today it would be open until promotion. The band is still computed and shown. Local SQL only.'
	},
	'eval.alarm.shadow_disagreement.enabled': {
		description: 'Raise an alarm when live and shadow verdicts of the live turn judge disagree.',
		hint: 'Local SQL over stored verdicts. No traffic is changed and nothing leaves the machine.'
	},
	'eval.alarm.metric_drop.enabled': {
		description: 'Raise an alarm when the live turn judge’s precision or recall drops.',
		hint: 'Local SQL reading eval.rates. No traffic is changed and nothing leaves the machine.'
	},
	'steerer.turn_guard.max_calls_per_day': {
		description:
			'Most model calls the turn guard makes in a day starting 02:00 SAST, quorum calls included.',
		hint: 'At the cap the open questions are recorded as daily_cap and left out of recall. Acts only while the turn_guard toggle is on.'
	},
	'steerer.turn_guard.label_live_passes': {
		description: 'Also label live evaluations that passed, from the operator’s next message.',
		hint: 'A treated fire is never labelled this way, because the nudge confounds the next message. Acts only while the turn_guard toggle is on.'
	},
	'steerer.turn_guard.fleet_seats': {
		description: 'Judge fleet seats’ done claims and unbacked waits as well, behind holdback.',
		hint: 'Relapse and authorised handback stay off for fleet seats. Acts only while the turn_guard toggle is on.'
	},
	'steerer.turn_guard.auto_demote': {
		description:
			'Move a live guard question back to shadow when its precision falls below its bar.',
		hint: 'An hourly check also demotes on measured harm in the holdback arm, and a wake question to append after two weeks over the wrong-wake ceiling. Demotion only reduces traffic changes. Applies within a minute.'
	},
	'guard.calibration.input_mode': {
		description:
			'off leaves the guard’s call unchanged; live adds a calibration block to its input.',
		hint: 'Switch on only after mike guard replay --calibration shows precision at least as good with the block. Applies within a minute.'
	},
	'guard.threshold.mode': {
		description:
			'off keeps each question’s static threshold; apply lets the daily pass set it from labelled bins.',
		hint: 'Each threshold stays within its floor and the ceiling; every change is written to config.change_log.'
	},
	'guard.threshold.steerer_bar': {
		description: 'Precision bar for the verifier and monitor thresholds (Wilson lower bound).',
		hint: 'Their confidence threshold rises to the lowest value that clears this bar. When none does, the pass records below_bar and keeps the threshold in force.'
	},
	'lesson_relations.enabled': {
		description: 'Propose supersedes, refines, recurs and contradicts relations between lessons.',
		hint: 'Runs nightly as the lesson_relations job. A contradiction the adjudicator agrees with retires the older lesson from supply; it stays searchable and nothing is deleted.'
	},
	'memory_review.enabled': {
		description:
			'Daily between 07:15 and 09:59 SAST: review what memory returned to sessions and record what did not help.',
		hint: 'Runs scripts/memory-review: a Claude Code session (Opus, file edits refused) through this proxy that reads what memory supplied since the last review, and records what did not help and the fix on the memory-keeper work thread and GitHub. It sends captured session text to Anthropic like any session. Its instructions are the memory_review.brief setting. One machine per database runs it.'
	},
	'supply_verdict.system_prompt': {
		description:
			'The instructions the supply-verdict pass gives its model for each card mike put into a request.',
		hint: 'Verdicts are used, came_back, corrected_anyway, ignored and not_applicable. A blank prompt falls back to the built-in text; Reset to default restores it.'
	},
	'memory_review.brief': {
		description: 'What the daily memory review session is told to do.',
		hint: 'scripts/memory-review reads it at the start of every run and puts today’s date before it. A blank brief falls back to the built-in text.'
	},
	'rerank_nightly.grading_prompt': {
		description:
			'The query the reranker scores a search’s first ten results against in the overnight pass.',
		hint: '{query} becomes the search query and {turn} the operator prompt of the turn that searched. The reranker is a cross-encoder, not a chat model, so this is a query, not instructions. A blank text falls back to the built-in one.'
	},
	'lesson_proposer.proposer_prompt': {
		description: 'The instructions that turn one judged correction into a proposed lesson.',
		hint: 'The answer schema is fixed, so the prompt must keep asking for its fields. A blank prompt falls back to the built-in text.'
	},
	'lesson_proposer.relate_prompt': {
		description:
			'The instructions that decide whether a new lesson is stored, skipped, merged or contradicts another.',
		hint: 'Also decides where the lesson belongs. A blank prompt falls back to the built-in text.'
	},
	'lesson_proposer.skill_review_prompt': {
		description:
			'The instructions of the reviewer that approves, patches or rejects a skill draft.',
		hint: 'It must keep the four decisions approve, patch, nothing_to_save and wrong_place. A blank prompt falls back to the built-in text.'
	},
	'lesson_relations.proposer_prompt': {
		description: 'The instructions of the model that proposes a relation between two lessons.',
		hint: 'A blank prompt falls back to the built-in text.'
	},
	'session_judge.max_turns_in_prompt': {
		description: 'Operator turns of a session sent to the session judge. The most recent are kept.'
	},
	'lesson_outcome.min_judged_supplies': {
		description:
			'Sessions a lesson must have been supplied to, with verdicts, before it can be retired.',
		hint: 'Checked in the nightly consolidation.'
	},
	mailbox_delivery_ttl_minutes: {
		description: 'Minutes an undelivered mailbox message may queue before it is dead-lettered.',
		hint: 'Bounds mail queued for a recipient that never takes another turn.'
	},
	mailbox_max_deliveries_per_turn: {
		description: 'Most mailbox reminders one turn receives. The newest are delivered first.',
		hint: 'The rest stay queued for a later turn or the expiry sweep.'
	},
	launch_use_sidecar: {
		description:
			'Route a launched session through the proxy-forward sidecar (HTTPS_PROXY). Off, it talks to this proxy directly.'
	},
	launch_proxy_forward_url: {
		description: 'Address of the proxy-forward sidecar a launched session routes through.',
		hint: 'If it does not answer, mike claude falls back to ANTHROPIC_BASE_URL and the session has no Remote Control channel.'
	},
	launch_ca_cert: {
		description: 'Path handed to NODE_EXTRA_CA_CERTS. Blank uses proxy-forward’s own certificate.',
		hint: 'Blank resolves to ~/.local/share/proxy-forward/ca-cert.pem, then <cwd>/.deploy/proxy-forward-ca.pem.'
	},
	launch_worktree_config: {
		description:
			'Colon-separated paths symlinked into a linked worktree when --worktree-ok is given.',
		hint: 'Blank uses the default three: .mcp.json, .env and .claude/settings.local.json.'
	},
	'llm.local.api_key_env': {
		description: 'Name of the environment variable holding the local server’s API key.',
		hint: 'Read at call time. A missing or empty variable sends no key, which suits a llama-server started without --api-key.'
	},
	'decisions.daily_spend_ceiling_usd': {
		description:
			'Most Jev calls may cost in a day starting 02:00 SAST, in USD. Past it decisions are skipped. 0 means no limit.'
	},
	'decisions.criteria_source.mode': {
		description:
			'Jev picks which linked work threads the operator asked a session to do; only their criteria join its verifier.'
	},
	'judge_lessons.auto_promote_min_evidence': {
		description:
			'Corrections needed before the proposer injects a candidate itself. 0 waits for the operator on all.',
		hint: '1 injects every candidate immediately.'
	},
	'judge_lessons.quiet_max_per_day': {
		description:
			'Daily call allowance while the quiet window has no recent primary traffic. 0 disables the boost.'
	},
	'rerank.tuning.enabled': {
		description:
			'Let the overnight worker adjust ranking settings when the day’s graded searches improve.',
		hint: 'Each change is recorded as a setting with the source rerank_tuner.'
	},
	'semantic.relapse_evidence': {
		description:
			'record stores similar earlier corrections in the guard’s evaluation record; input also adds the best one to its prompt.'
	},
	'knowledge_embedding.budget_secs': {
		description: 'Seconds one sweep keeps embedding before it rests.',
		hint: 'Near the interval, the embedder works almost continuously on a backlog.'
	},
	'knowledge_embedding.concurrency': {
		description:
			'Sources sent to the embedding model in parallel. Higher is faster until the server is the limit.'
	},
	'search.ranking.lexical_weight': {
		description: 'How much a keyword match counts when ordering search results.',
		hint: 'The overnight tuner may change it when rerank.tuning.enabled is on.'
	},
	'search.ranking.semantic_weight': {
		description: 'How much a match on meaning counts when ordering search results.',
		hint: 'The overnight tuner may change it when rerank.tuning.enabled is on.'
	},
	'weasel_intercept.correction_prompt': {
		description:
			'Prompt injected as a user turn when a flagged phrase is detected. {word} is the flagged phrase.',
		hint: 'Cannot be blank. Reset to default restores the built-in one.'
	},
	'compression_dedup.enabled': {
		description: 'Replace a duplicate Read or cat result with a short stub before forwarding.',
		hint: 'Off, duplicates are still measured but forwarded unchanged.'
	},
	'dossier.flush_interval_ms': {
		description:
			'Milliseconds the dossier builder waits after a turn closes, so a burst is built in one batch.'
	},
	'eval.labels.holdout_percent': {
		description:
			'Share of newly labelled turns assigned to the holdout split, by a hash of the turn id.',
		hint: 'A turn’s split never changes after its first label.'
	},
	'eval.relay_labels_enabled': {
		description:
			'Let a session record the operator’s quoted words about a turn as a relayed label.',
		hint: 'Never gold. Off, relay_label is refused with a message naming this setting.'
	},
	'eval.rollup.enabled': {
		description: 'Run the daily evaluation rollup and its alarms. Local SQL only.'
	},
	'eval.rollup.hour_utc': {
		label: 'Rollup hour',
		description: 'Hour from which the daily rollup runs: 3 is 05:00 SAST.',
		hint: 'The number counts hours on the server clock, which is two hours behind SAST. 3 runs after the day’s turns have closed.'
	},
	'decisions.turn_guard.hold_below': {
		description:
			'A fire whose combined pre-check score is below this is held; in shadow it is only marked.'
	},
	'eval.alarm.label_mix.min_turns': {
		description:
			'Fewest judged real turns in the 7-day window before the label-mix alarm can fire.',
		hint: 'The baseline needs three times this. Local SQL only.'
	},
	'eval.alarm.label_mix.min_tvd': {
		description: 'Total variation distance the label mix must exceed before the alarm fires.'
	},
	'eval.alarm.shadow_disagreement.min_n': {
		description:
			'Fewest turns judged by both live and shadow bundles in 14 days before kappa is trusted.'
	},
	'eval.alarm.shadow_disagreement.min_kappa': {
		description:
			'Kappa on the reaction axis below which the shadow bundle no longer agrees with the live one.'
	},
	'steerer.turn_guard.max_label_calls_per_day': {
		description:
			'Most labeller calls in a day starting 02:00 SAST, labelling shadow rows from the operator’s next message.',
		hint: 'Acts only while the turn_guard toggle is on.'
	},
	'steerer.turn_guard.holdback_pct': {
		description:
			'Share of a live question’s would-fires withheld at random as the control arm. 0 turns measurement off.',
		hint: 'Applies within a minute.'
	},
	'guard.threshold.weight.next_message': {
		description:
			'Weight of a label inferred from the operator’s next message. 1 counts it fully, 0 ignores it.',
		hint: 'It is the weakest source because the next message may be about something else.'
	},
	'directives.proposer.sources': {
		description:
			'Sources the daily directive proposer runs: repeated_directive, confirmed_handback.'
	},
	'lesson_relations.proposer_model': {
		description:
			'Model that proposes a relation from an evidence bundle. Must differ from the adjudicator.',
		hint: 'An OpenRouter model, or codex/<model>.'
	},
	'lesson_relations.candidate_distance_threshold': {
		description:
			'Cosine distance below which a same-project lesson pair becomes a relation candidate.',
		hint: 'Nomination only: kind, direction and status always come from evidence.'
	},
	'lesson_proposer.placement_prompt': {
		description:
			'The instructions that choose a lesson’s home: rule, skill, agent, memory or nowhere.',
		hint: 'A blank prompt falls back to the built-in text.'
	},
	'lesson_proposer.shape_prompt': {
		description: 'The instructions that rewrite an over-long lesson into short rules.',
		hint: 'A blank prompt falls back to the built-in text.'
	},
	'lesson_proposer.topic_prompt': {
		description: 'The instructions that give each lesson a short kebab-case topic.',
		hint: 'A blank prompt falls back to the built-in text.'
	},
	'lesson_proposer.skill_author_prompt': {
		description: 'The instructions that write a skill draft from a topic’s accepted lessons.',
		hint: 'A blank prompt falls back to the built-in text.'
	},
	'lesson_proposer.skill_trigger_prompt': {
		description:
			'The instructions of the test that asks which skills a model would load for each message.',
		hint: 'A blank prompt falls back to the built-in text.'
	},
	'lesson_relations.adjudicator_prompt': {
		description: 'The instructions of the second model that checks each proposed relation.',
		hint: 'A blank prompt falls back to the built-in text.'
	},
	'llm.provider_models.openrouter.fast': {
		description:
			'Model for the fast roles under openrouter: session judge, lesson proposer, relations adjudicator.'
	},
	'llm.provider_models.openrouter.standard': {
		description: 'Model for the standard roles under openrouter: turn judge.'
	},
	'llm.provider_models.openrouter.strong': {
		description:
			'Model for the strong roles under openrouter: steerers, turn guard labeller, relations proposer.'
	},
	'llm.provider_models.claude.fast': {
		description:
			'Model for the fast roles under claude: session judge, lesson proposer, relations adjudicator.'
	},
	'llm.provider_models.claude.standard': {
		description: 'Model for the standard roles under claude: turn judge.'
	},
	'llm.provider_models.claude.strong': {
		description:
			'Model for the strong roles under claude: steerers, turn guard labeller, relations proposer.'
	},
	'llm.provider_models.codex.fast': {
		description:
			'Model for the fast roles under codex: session judge, lesson proposer, relations adjudicator.'
	},
	'llm.provider_models.codex.standard': {
		description: 'Model for the standard roles under codex: turn judge.'
	},
	'llm.provider_models.codex.strong': {
		description:
			'Model for the strong roles under codex: steerers, turn guard labeller, relations proposer.'
	},
	'llm.provider_models.agy.fast': {
		description:
			'Model for the fast roles under agy: session judge, lesson proposer, relations adjudicator.'
	},
	'llm.provider_models.agy.standard': {
		description: 'Model for the standard roles under agy: turn judge.'
	},
	'llm.provider_models.agy.strong': {
		description:
			'Model for the strong roles under agy: steerers, turn guard labeller, relations proposer.'
	},
	'steerer.model': {
		description:
			'Default model for the steerers’ verdict calls. Sub-judges inherit it unless they set their own.'
	},
	'steerer.openrouter_api_key_env': {
		description: 'Name of the environment variable holding the OpenRouter API key.',
		hint: 'Set it in the proxy’s environment, then use Verify to confirm it is present and non-empty.'
	},
	'eval.alarm.label_mix.min_chi2': {
		description:
			'Chi-squared floor (df 3) the label mix must exceed, so small-sample swings do not fire.'
	},
	'eval.alarm.label_band.corrected_min': {
		description: 'Lowest weekly correction rate expected on replied real turns.'
	},
	'eval.alarm.label_band.corrected_max': {
		description: 'Highest weekly correction rate expected on replied real turns.'
	},
	'eval.alarm.budget_refusals.min_share': {
		description: 'Share of a role’s calls refused over 24 hours at which the alarm fires.'
	},
	'eval.alarm.judge_call_loop.max_calls_per_row': {
		description:
			'Successful session-judge calls per live verdict row in 24 hours above which the alarm fires.'
	}
};
