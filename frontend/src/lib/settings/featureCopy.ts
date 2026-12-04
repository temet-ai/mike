export interface FeatureCopy {
	label: string;
	description: string;
	/** Restart and roadmap notes, shown in the info tooltip beside the label. */
	hint?: string;
	/** Words a search should also match. Never shown. */
	find?: string;
}

export const FEATURE_COPY: Record<string, FeatureCopy> = {
	reminders: {
		label: 'Project reminders',
		description: "Adds the project's lessons and reminders to the prompt at the start of each turn."
	},
	recall_injector: {
		label: 'Recall from project memory',
		description: 'Adds earlier turns from project memory that resemble the current one.'
	},
	reminder_on_token: {
		label: 'Resolved-answer reminders',
		description: 'When a search matches a known question, attaches its resolved answer.'
	},
	mailbox_redelivery: {
		label: 'Mailbox redelivery',
		description:
			'Keeps attaching a message from another session until it is acknowledged. Off, each message is delivered once.'
	},
	native_peer_mail: {
		label: 'Mail as messages from other sessions',
		description:
			'Delivers mail as a message from another session, naming the sender. Off, it arrives as a mike channel message.',
		find: 'cross-session native peer SendMessage inbox socket mail channel'
	},
	mod_lesson_delivery: {
		label: 'Lessons delivered by the mike mod',
		description:
			'The mike mod adds the lessons that fit a prompt once, tagged with their numbers, and mike stops adding lessons to that session.',
		find: 'lessons hook context transcript mod tether prompt submit'
	},
	repeated_notices: {
		label: 'Repeated notices',
		description:
			'Sends each repeated Claude Code notice to a session once and removes later copies. The original is always captured.',
		find: 'disclaimer permission laundering not from your user mid-turn message wrapper'
	},
	decisions: {
		label: 'Jev decisions',
		description:
			"Asks Jev narrow questions at mike's decision points. Each point has its own mode under Decisions.",
		find: 'jev typesafe openrouter pre-check precheck shadow hold nudge'
	},
	side_calls: {
		label: 'Side calls',
		description:
			"Fills each session's roster name, goal and next steps from its last turns with a small model call.",
		find: 'side call bookkeeping roster goal next steps gemma local haiku'
	},
	conditions: {
		label: 'Conditions',
		description:
			'Lets a session register what it is waiting for and what mike does when it holds: push a message, resume the session or start a new one.',
		hint: 'A condition can be a time, another session finishing a turn, a fleet event or a read-only query. Nothing is sent off this machine. A change applies on the next pass.',
		find: 'conditions wait for wake resume schedule later deadline return session when'
	},
	change_record: {
		label: 'Record of what changed',
		description:
			'Records every file change, commit and push in each checkout a session works in, with the session that made it.',
		find: 'what changed git status file watcher who edited history'
	},
	client_serves_self_identity: {
		label: 'tether adds the session id reminder',
		description:
			"tether adds the session's id and the mike tools to use it with; mike stops adding them for that session.",
		find: 'tether client serves stage self identity'
	},
	client_serves_workspace_briefing: {
		label: 'tether adds the workspace briefing',
		description:
			"tether adds the session's peers and its own name, role and goal; mike stops adding them for that session.",
		find: 'tether client serves stage briefing roster'
	},
	client_serves_change_record_tail: {
		label: 'tether says what others changed',
		description:
			'tether adds what other sessions changed since the session last looked; mike stops adding it for that session.',
		find: 'tether client serves stage change tail'
	},
	client_serves_reminders: {
		label: 'tether adds analyzer findings',
		description:
			"tether adds the findings from the session's last answer; mike stops adding them for that session.",
		find: 'tether client serves stage reminders findings diagnostics'
	},
	client_serves_recall: {
		label: 'tether answers recall requests',
		description:
			'tether adds the lessons for a topic the model asks to recall; mike stops adding them for that session.',
		find: 'tether client serves stage recall mem'
	},
	client_serves_agent_lessons: {
		label: 'tether gives subagents their lessons',
		description:
			'tether gives a subagent its agent lessons when it starts; mike stops adding them for that session.',
		find: 'tether client serves stage agent lessons subagent'
	},
	client_serves_prompt_shaping: {
		label: 'tether applies filter rules and compositions',
		description:
			"tether applies the project's filter rules, lazy sections and compositions; mike stops rewriting that session's requests.",
		find: 'tether client serves stage filter lazy sections compositions'
	},
	client_serves_weasel_guard: {
		label: 'tether guards the words',
		description:
			"tether cuts the session's answers at the forbidden words; mike stops intercepting that session's answers.",
		find: 'tether client serves stage weasel intercept word guard'
	},
	client_serves_mail: {
		label: 'tether delivers mail and launch briefs',
		description:
			"tether delivers the session's mike mail and launch briefs; mike stops adding them to that session's requests.",
		find: 'tether client serves stage mail mailbox launch brief'
	},
	client_serves_git_read_hint: {
		label: 'tether gives the git read hint',
		description:
			"After a session reads git status, diff or log, tether points it at what other sessions changed; mike stops adding that hint to the session's requests.",
		find: 'tether client serves stage git read hint what changed'
	},
	client_serves_memory_keeper: {
		label: 'tether gives the work thread card',
		description:
			'tether adds the card of the work thread a prompt continues, and mike stops adding it for that session.',
		find: 'tether client serves stage memory keeper thread card'
	},
	self_identity_reminder: {
		label: 'Session id reminder',
		description:
			'Tells each session its own session id and the mike tools that take it, so it can name itself to them.',
		find: 'self identity session id reminder who am i'
	},
	workspace_briefing: {
		label: 'Workspace briefing',
		description:
			'Tells each session which other sessions work in the same project, and its own name, role and goal.',
		find: 'workspace briefing peers roster role goal name'
	},
	workspace_capture_registration: {
		label: 'Roster registration',
		description:
			"Puts a session on its project's roster when mike captures its first request, so other sessions can find and mail it.",
		find: 'workspace roster register capture registration peers'
	},
	channel_link_sweep: {
		label: 'Remote Control channel links',
		description:
			'Links each running session to its Remote Control channel, so a message from the app reaches the right session.',
		find: 'channel link sweep remote control phone app'
	},
	directive_proposer: {
		label: 'Repeated-directive proposals',
		description:
			'Looks across sessions for directives you keep repeating and hand-backs, and records them as proposals for you to review.',
		find: 'directive proposer rollup handback repeated asks'
	},
	judge_lessons: {
		label: 'Lesson proposals and checks',
		description:
			'Proposes lessons from judged turns and checks whether the lessons a session was given helped; sends turn text to OpenRouter.',
		find: 'judge lessons proposer supply verdict openrouter'
	},
	judge_worker: {
		label: 'Turn judge',
		description:
			"Judges each finished turn (what the operator did next, what was delivered) with a model on OpenRouter, which receives the turn's text.",
		find: 'judge worker turn verdict reaction delivery openrouter'
	},
	session_judge: {
		label: 'Session judge',
		description:
			"Judges each session when it ends, with a model on OpenRouter, which receives the session's text; off, ended sessions stay unjudged.",
		find: 'session judge end verdict openrouter'
	},
	launch_brief: {
		label: 'Spawn briefs as mail',
		description:
			"Also mails a spawned session's brief from mike, besides storing it as a session note; the mail counts as read once it reaches the session.",
		find: 'launch brief spawn mail note'
	},
	prompt_assistant: {
		label: 'Prompt assistant',
		description:
			'Says whether the prompt assistant, a local service that rewords captured system prompts on request, should be running; mike doctor warns when it is on and nothing answers.',
		find: 'prompt assistant reword system prompt service'
	},
	retention_sweep: {
		label: 'Retention sweep',
		description:
			'Periodically deletes expired sessions, orphaned messages and runtime observations under the retention settings; off, nothing is deleted.',
		find: 'retention sweep expire delete cleanup'
	},
	turn_guard: {
		label: 'Turn guard',
		description:
			'At the end of a turn, asks four guard questions and, once you promote one, appends a note or wakes the session.',
		hint: 'Every question starts in shadow, where answers are only recorded, until you promote it.',
		find: 'turn guard shadow append wake steerer'
	},
	wright: {
		label: 'Wright',
		description:
			'Runs Wright, which checks mike for faults, finds the cause of each and files a finding or a repair.',
		find: 'wright problems investigator checks'
	},
	memory_keeper: {
		label: 'Work thread cards',
		description:
			'Keeps a short card for each open work thread: where it stands, what is next, blockers, the last handoff, decisions since, open promises and unmet asks.',
		hint: 'Built from the database on one machine; nothing leaves the machine. Turning it off stops the builder; turning it back on needs a restart.',
		find: 'memory keeper thread card continue work thread'
	},
	change_record_tail: {
		label: 'Say what changed on answers',
		description:
			'Adds a few lines saying what other sessions changed since a session last looked to the answers it already gets when it commits or asks for a check. Needs the record of what changed.',
		find: 'since you last looked what changed tail'
	},
	code_scan: {
		label: 'Scan edited code',
		description:
			'Scans each file a session changes with the built-in ast-grep rules and records what the change added or fixed. Needs the record of what changed; nothing leaves the machine.',
		find: 'mike-code ast-grep scan edit findings rules'
	},
	code_findings: {
		label: 'Tell sessions what their edit added',
		description:
			'Adds one note, grouped by file and rule, naming what a session’s own edits just added. It waits for the session’s next request and never wakes it. Off, findings are only recorded.',
		find: 'mike-code ast-grep findings reminder fix'
	},
	dossier_builder: {
		label: 'Dossier builder',
		description: 'Builds the facts about each turn from captured data. Nothing leaves the machine.'
	},
	seat_memory_index: {
		label: 'Fleet seat work in knowledge search',
		description:
			'Knowledge search also finds fleet seat briefs, reports and mail, labelled by seat and run and ranked below your own material.',
		hint: 'Turning it back on needs a restart.',
		find: 'seat fleet worker report brief mail search index'
	},
	semantic_context: {
		label: 'Semantic context',
		description:
			'Lets mike find earlier corrections that resemble a turn, using the local embedding model. Nothing leaves the machine.'
	},
	fleet_auto_start: {
		label: 'Start fleets on their own',
		description:
			'When on, mike starts a fleet as soon as its description is complete. When off, it waits for you to run mike fleet start.'
	},
	agent_lessons: {
		label: 'Agent lessons',
		description: "Adds lessons tied to a sub-agent to that sub-agent's prompts."
	}
};

export type OtherPageHref = '/settings/steering' | '/settings/workers' | '/settings/flagging';
export interface OtherPageFeature extends FeatureCopy {
	page: string;
	href: OtherPageHref;
}

// Switches that live on another settings page. They stay off this page until
// a search matches one, so a search here still finds every switch.
export const OTHER_PAGE_FEATURES: Record<string, OtherPageFeature> = {
	steerer: {
		label: 'Steerer — acts on live sessions',
		description:
			'Checks each turn of an enrolled session and nudges it back while it is still running. Needs an OpenRouter key.',
		page: 'Steering',
		href: '/settings/steering'
	},
	weasel_intercept: {
		label: 'Live correction',
		description:
			'Cuts a reply where a listed phrase appears and continues it with a corrected answer.',
		find: 'weasel forbidden words',
		page: 'Flagging',
		href: '/settings/flagging'
	},
	lesson_worker: {
		label: 'Lesson worker',
		description:
			'Merges lessons found in sessions into project memory and removes duplicates. Runs on this machine.',
		page: 'Workers',
		href: '/settings/workers'
	},
	harvester: {
		label: 'Harvester',
		description: 'Finds lessons in finished turns: corrections, conventions and warnings.',
		page: 'Workers',
		href: '/settings/workers'
	},
	db_resync: {
		label: 'Local DB resync',
		description:
			'Copies rows captured locally while the remote database was unreachable back into it. Runs once at startup.',
		page: 'Workers',
		href: '/settings/workers'
	}
};
