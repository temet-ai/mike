import type {
	MachineNow,
	MikeState,
	ProjectState,
	RepeatedFailure,
	Fact,
	SessionState,
	InstructionFile,
	InstructionKind
} from '$lib/api/state';

/** An ISO time the given seconds before now, so relative ages read the same whenever a story runs. */
const ago = (secs: number): string => new Date(Date.now() - secs * 1000).toISOString();

export const STATE_SESSION_ID = '9d9b690e-cb59-4607-81f0-c96bdb3ff9b2';

export const SESSION_STATE: SessionState = {
	session: {
		id: 4821,
		session_uuid: STATE_SESSION_ID,
		kind: 'interactive',
		kind_rule: 'interactive_cli',
		launcher: 'person',
		launcher_rule: 'entrypoint_cli',
		launched_for: null,
		seat_role: null,
		client: 'claude-code',
		client_version: '2.1.284',
		model: 'claude-opus-4-8',
		permission_mode: 'bypassPermissions',
		context_window: 1000000,
		parent_session_id: 4790,
		parent_session_uuid: '5c1e0a77-3b52-4d0e-9a41-2f6d8b7c9e10',
		first_seen: '2026-12-10T05:10:00Z',
		last_seen: '2026-12-10T09:40:00Z'
	},
	place: {
		machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a01',
		machine_name: 'omit',
		location_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a11',
		root_path: '/mnt/data/projects/temet/temet-proxy',
		project_id: 3,
		project_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a5b',
		project_resolution: 'location'
	},
	lifecycle: {
		lifecycle: 'active',
		last_active_at: ago(40),
		ended_at: null,
		ended_reason: null
	},
	context: { id: 903, began_at: '2026-12-10T08:15:00Z', cause: 'cleared' },
	contexts: [
		{ id: 903, began_at: '2026-12-10T08:15:00Z', cause: 'cleared' },
		{ id: 871, began_at: '2026-12-10T07:02:00Z', cause: 'compacted' },
		{ id: 842, began_at: '2026-12-10T05:10:00Z', cause: 'first' }
	],
	holds: {
		blocks: [
			{ source: 'launch_brief', carrier: 'proxy', blocks: 1, repeats: 0 },
			{ source: 'lessons', carrier: 'proxy', blocks: 3, repeats: 2 },
			{ source: 'recall', carrier: 'context', blocks: 2, repeats: 0 },
			{ source: 'reminder', carrier: 'client', blocks: 4, repeats: 0 },
			{ source: 'steer', carrier: 'missed', blocks: 1, repeats: 0 }
		],
		lessons: [
			{
				lesson_id: 3902,
				topic: 'frontend',
				revision: 1,
				route: 'session_start',
				held_at: '2026-12-10T08:15:30Z'
			},
			{
				lesson_id: 3896,
				topic: 'database',
				revision: 2,
				route: 'recall',
				held_at: '2026-12-10T08:40:00Z'
			},
			{
				lesson_id: 3863,
				topic: null,
				revision: 1,
				route: 'session_start',
				held_at: '2026-12-10T08:15:30Z'
			}
		],
		lessons_decided_in_context: 5,
		client_stages: ['memory', 'skills'],
		memos: [
			{ name: 'lesson_decided', count: 5 },
			{ name: 'recall_shown', count: 2 }
		]
	},
	actors: {
		calls_24h: 48,
		daily_call_cap: 50,
		calls_by_actor_24h: [
			{ name: 'turn_judge', count: 31 },
			{ name: 'steerer', count: 12 },
			{ name: 'session_judge', count: 5 }
		],
		steers_24h: 3,
		last_judged: [
			{ judge: 'turn_judge', at: ago(130), operator_turn_id: 7712 },
			{ judge: 'session_judge', at: ago(2900), operator_turn_id: null }
		]
	}
};

const T = '2026-12-10T09:55:00Z';
const ok = (since: string) => ({ ok: true, detail: null, checked_at: T, since });

function caps(failed: Record<string, string> = {}): MachineNow['capabilities'] {
	const keys = [
		'provider:openrouter',
		'provider:claude',
		'provider:codex',
		'provider:local',
		'cli:claude',
		'account:claude',
		'cli:codex',
		'cli:agy',
		'key:openrouter',
		'endpoint:embedder',
		'setting:judge.model'
	];
	return Object.fromEntries(
		keys.map((k) => [
			k,
			failed[k]
				? { ok: false, detail: failed[k], checked_at: T, since: '2026-12-10T07:30:00Z' }
				: ok('2026-12-02T10:00:00Z')
		])
	);
}

const BUILD = '51479fa5a0c1d2e3f4a5b6c7d8e9f0a1b2c3d4e5';
const OLD_BUILD = '8c4fff7ae9b1c2d3e4f5a6b7c8d9e0f1a2b3c4d5';
const BUILD_COMMITTED_AT = '2026-12-10T04:40:00Z';

export const MACHINES: MachineNow[] = [
	{
		machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a01',
		name: 'omit',
		name_source: 'config',
		host_name: 'omit',
		version: 14,
		boot_id: 212,
		build_sha: BUILD,
		build_version: '0.41.2',
		started_at: '2026-12-10T05:00:00Z',
		heartbeat_at: ago(30),
		heartbeat_age_secs: 30,
		up: true,
		up_basis: 'heartbeat',
		caps_known: true,
		capabilities: caps(),
		roles: ['proxy', 'judge_worker', 'lesson_worker'],
		sidecar_version: '0.41.2',
		sidecar_seen_at: '2026-12-10T09:54:50Z',
		sidecar_up: true,
		build_committed_at: BUILD_COMMITTED_AT,
		behind: false,
		newest_build_sha: BUILD
	},
	{
		machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a02',
		name: 'mac',
		name_source: 'hostname',
		host_name: 'dawids-macbook',
		version: 14,
		boot_id: 87,
		build_sha: BUILD,
		build_version: '0.41.2',
		started_at: '2026-12-10T06:20:00Z',
		heartbeat_at: ago(50),
		heartbeat_age_secs: 50,
		up: true,
		up_basis: 'heartbeat',
		caps_known: true,
		capabilities: caps({
			'account:claude': 'HTTP 403: a payment is past due',
			'cli:agy': 'agy not found on PATH',
			'setting:judge.model': 'judge.model names claude/haiku, which this machine cannot run'
		}),
		roles: ['proxy'],
		sidecar_version: '0.41.2',
		sidecar_seen_at: '2026-12-10T09:54:40Z',
		sidecar_up: true,
		build_committed_at: BUILD_COMMITTED_AT,
		behind: false,
		newest_build_sha: BUILD
	},
	{
		machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a03',
		name: 'deus',
		name_source: 'config',
		host_name: 'deus',
		version: 14,
		boot_id: 31,
		build_sha: BUILD,
		build_version: '0.41.2',
		started_at: '2026-12-08T11:00:00Z',
		heartbeat_at: ago(7200),
		heartbeat_age_secs: 7200,
		up: false,
		up_basis: 'heartbeat',
		caps_known: true,
		capabilities: caps(),
		roles: ['arm_builder'],
		sidecar_version: null,
		sidecar_seen_at: ago(7260),
		sidecar_up: false,
		build_committed_at: BUILD_COMMITTED_AT,
		behind: false,
		newest_build_sha: BUILD
	},
	{
		machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a04',
		name: 'ha',
		name_source: 'config',
		host_name: 'core-ssh',
		version: 12,
		boot_id: 9,
		build_sha: BUILD,
		build_version: '0.41.2',
		started_at: '2026-12-10T06:00:00Z',
		heartbeat_at: ago(40),
		heartbeat_age_secs: 40,
		up: true,
		up_basis: 'heartbeat',
		caps_known: false,
		capabilities: {},
		roles: [],
		sidecar_version: null,
		sidecar_seen_at: null,
		sidecar_up: false,
		build_committed_at: BUILD_COMMITTED_AT,
		behind: false,
		newest_build_sha: BUILD
	},
	{
		machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a05',
		name: 'infra',
		name_source: 'config',
		host_name: 'infra',
		version: 14,
		boot_id: 44,
		build_sha: OLD_BUILD,
		build_version: '0.41.1',
		started_at: '2026-12-09T20:00:00Z',
		heartbeat_at: ago(20),
		heartbeat_age_secs: 20,
		up: true,
		up_basis: 'heartbeat',
		caps_known: true,
		capabilities: caps(),
		roles: [],
		sidecar_version: '0.41.1',
		sidecar_seen_at: '2026-12-10T09:54:55Z',
		sidecar_up: true,
		build_committed_at: '2026-12-08T09:12:00Z',
		behind: true,
		newest_build_sha: BUILD
	}
];

export const MIKE_STATE_OK: MikeState = {
	status: 'ok',
	alerts: [],
	notices: [],
	read_at: T,
	machines: [],
	roles: [],
	roles_known: true,
	roles_read_at: T,
	work: [],
	work_known: true,
	work_read_at: T,
	failing_read_at: T,
	failing: [],
	state: {}
};

const OMIT = '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a01';
const MAC = '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a02';

const on = (kind: 'job' | 'worker', name: string, machine: string, uuid: string) => ({
	kind,
	name,
	machine_uuid: uuid,
	machine_name: machine,
	anchor: `failing-${kind}-${uuid}-${name}`
});

const PROMOTE_ALARM = 'an alarm (exit code 3)';
const PROMOTE_TIMES = {
	ended: PROMOTE_ALARM,
	times: 41,
	since: '2026-12-05T20:33:00Z',
	last_at: '2026-12-10T03:33:00Z'
};
const AUDIT_TIMES = {
	ended: 'an alarm (exit code 1)',
	times: 3,
	since: '2026-11-22T06:04:00Z',
	last_at: '2026-12-06T06:04:00Z'
};

/** What keeps failing, one row for each shape the Machines page draws. */
export const FAILING: RepeatedFailure[] = [
	{
		...on('job', 'learning_promote', 'omit', OMIT),
		passes: [
			{
				pass: null,
				first_at: PROMOTE_TIMES.since,
				last_at: PROMOTE_TIMES.last_at,
				reasons: [
					{
						...PROMOTE_TIMES,
						text: 'edited by hand: /home/op/mike/.claude/rules/mike-lessons.md'
					}
				],
				differing_latest: []
			}
		],
		report: {
			run_id: 48213,
			finished_at: PROMOTE_TIMES.last_at,
			path: '/home/op/.local/state/mike-learning-promotion/latest.json'
		},
		report_path: '/home/op/.local/state/mike-learning-promotion/latest.json'
	},
	{
		...on('job', 'lesson_relations', 'mac', MAC),
		passes: [
			{
				pass: null,
				first_at: '2026-12-03T22:06:00Z',
				last_at: '2026-12-09T22:06:00Z',
				reasons: [
					{
						ended: 'exit code 1',
						text: 'Error: the second model did not answer in 120 seconds',
						times: 6,
						since: '2026-12-03T22:06:00Z',
						last_at: '2026-12-08T22:06:00Z'
					}
				],
				differing_latest: [
					{
						ended: 'exit code 2',
						text: 'Error: the database refused the connection: too many clients already'
					}
				]
			}
		],
		report: null,
		report_path: null
	},
	{
		...on('job', 'usage_audit', 'omit', OMIT),
		passes: [
			{
				pass: null,
				first_at: AUDIT_TIMES.since,
				last_at: AUDIT_TIMES.last_at,
				reasons: [
					{
						...AUDIT_TIMES,
						text: 'filter rule "Shortens the tool list" has not applied since 6 Nov'
					},
					{
						...AUDIT_TIMES,
						text: "1 alarm about mike's own judges is open, since 2 Nov 2026 — see /settings/workers"
					},
					{
						...AUDIT_TIMES,
						text: 'cache re-write rate is 14.2 percent, over its line of 8 percent'
					},
					{
						...AUDIT_TIMES,
						text: 'mean context is 312,480 tokens, over its line of 250,000, driven by 6 sessions in /mnt/data/projects/temet/temet-proxy/.claude/worktrees/issue-1180 that were never compacted'
					}
				],
				differing_latest: []
			}
		],
		report: null,
		report_path: '/home/op/.local/state/mike-audit/2026-12-06.txt'
	},
	{
		...on('worker', 'memory_keeper', 'omit', OMIT),
		passes: [
			{
				pass: 'scheduled',
				first_at: '2026-12-07T04:00:00Z',
				last_at: '2026-12-10T09:50:00Z',
				reasons: [
					{
						text: 'error returned from database: duplicate key value violates unique constraint "memory_items_project_id_kind_content_sha256_key": Key (project_id, kind, content_sha256)=(3, decision, \\x9f3a51c08e7744bb19d2e6b0a4c7f3d85512ab90ce6b7f1d2208e5a94f6c3b17) already exists., while writing the consolidated items of 14 sessions, item 212 of 640, statement INSERT INTO memory.items (project_id, kind, content, content_sha256, source_turn_id) VALUES ($1, $2, $3, $4, $5) RETURNING id',
						times: 212,
						since: '2026-12-07T04:00:00Z',
						last_at: '2026-12-10T09:50:00Z'
					},
					{
						text: 'no project folder for location 0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a11',
						times: 9,
						since: '2026-12-10T07:10:00Z',
						last_at: '2026-12-10T09:50:00Z'
					}
				],
				differing_latest: []
			},
			{
				pass: 'event',
				first_at: '2026-12-09T14:20:00Z',
				last_at: '2026-12-10T09:41:00Z',
				reasons: [
					{
						text: 'the embedding server did not answer: connection refused',
						times: 57,
						since: '2026-12-09T14:20:00Z',
						last_at: '2026-12-10T09:41:00Z'
					}
				],
				differing_latest: []
			}
		],
		report: null,
		report_path: null
	}
];

const notice = (id: string, label: string, detail: string, href?: string): Fact => ({
	id,
	label,
	state: 'degraded',
	affects_sessions: false,
	known: true,
	detail,
	fix: '',
	...(href ? { href } : {}),
	observed_at: T
});

const JOB_FAILING = notice(
	'job_failing',
	'Job keeps failing',
	'learning_promote on omit has failed the same way 41 times in a row since 2026-12-05 20:33 UTC. It ended with an alarm (exit code 3): edited by hand: /home/op/mike/.claude/rules/mike-lessons.md',
	`/machines#${FAILING[0]!.anchor}`
);

/** One job that keeps failing, and a fact that could not be read. */
export const MIKE_STATE_ONE_NOTICE: MikeState = {
	...MIKE_STATE_OK,
	notices: [
		JOB_FAILING,
		{ ...notice('listener', 'Config listener', 'Not known since the start'), known: false }
	],
	failing: [FAILING[0]!]
};

export const MIKE_STATE_DEGRADED: MikeState = {
	...MIKE_STATE_OK,
	status: 'degraded',
	alerts: [
		{
			id: 'llm_credit',
			label: 'LLM credit',
			state: 'degraded',
			affects_sessions: true,
			known: true,
			detail: 'OpenRouter reports 0.80 USD left; background workers pause at 0.50 USD.',
			fix: 'Add credit at https://openrouter.ai/settings/credits. Workers resume on their own.',
			observed_at: T
		},
		{
			id: 'semantic_recall',
			label: 'Semantic recall',
			state: 'degraded',
			affects_sessions: true,
			known: true,
			detail:
				'The embedding endpoint at 192.168.1.20:11434 did not answer; recall falls back to keywords.',
			fix: 'Start Ollama on the embedding host, or choose another endpoint on the embedding settings page.',
			observed_at: T
		}
	],
	notices: [
		{
			id: 'restart_pending',
			label: 'Restart pending',
			state: 'degraded',
			affects_sessions: false,
			known: true,
			detail: 'Two settings need a restart to apply.',
			fix: 'Restart mike.',
			observed_at: T
		}
	]
};

/** Two alerts and six notices, two of them about LLM links. */
export const MIKE_STATE_MANY_NOTICES: MikeState = {
	...MIKE_STATE_DEGRADED,
	notices: [
		JOB_FAILING,
		notice(
			'worker_failing',
			'Worker keeps failing',
			'memory_keeper on omit has failed the same way 212 times in a row since 2026-12-07 04:00 UTC in its scheduled passes, and 57 times in a row since 2026-12-09 14:20 UTC in its event passes. The reason: error returned from database: duplicate key value violates unique constraint "memory_items_project_id_kind_content_sha256_key" (and 2 more reasons)',
			`/machines#${FAILING[3]!.anchor}`
		),
		notice('link', 'LLM link', 'LLM link provider:agy is logged out'),
		notice('link', 'LLM link', 'LLM link provider:local is unreachable'),
		notice('worker_role', 'Worker role', 'Worker role steerer is lease expired'),
		notice(
			'side_calls',
			'Side calls',
			'Side calls run on openrouter/deepseek-v4. The first model, local/gemma-4-12b, is left out since 2026-12-04 20:21 UTC: the local LLM: unreachable: connect.'
		)
	],
	failing: FAILING
};

const CLAUDE_REFUSAL =
	"Claude's answer: HTTP 403: Claude Code can't use your Claude subscription, usually because your plan has ended or a payment is past due · Pay or renew at https://claude.ai/settings/billing (if you just paid, try again shortly).";

/** What /api/mike/state says while Claude refuses the accounts on the named machines. */
function claudeAccountRefused(machines: string, names: string): MikeState {
	return {
		...MIKE_STATE_OK,
		status: 'degraded',
		alerts: [
			{
				id: 'claude_account',
				label: 'Claude account',
				state: 'degraded',
				affects_sessions: true,
				known: true,
				detail: `Claude has refused the account on ${machines}. ${CLAUDE_REFUSAL}`,
				fix: `Run \`claude auth login\` on ${names}, or pay or renew at [Claude's billing page](https://claude.ai/settings/billing). mike tries again every 30 minutes.`,
				observed_at: T
			}
		]
	};
}

export const MIKE_STATE_CLAUDE_ACCOUNT_REFUSED = claudeAccountRefused(
	'studio (since 2026-12-10 07:30 UTC)',
	'studio'
);

export const MIKE_STATE_CLAUDE_ACCOUNTS_REFUSED = claudeAccountRefused(
	'studio (since 2026-12-10 07:30 UTC), laptop (since 2026-12-10 08:14 UTC) and rack (since 2026-12-10 09:21 UTC)',
	'studio, laptop and rack'
);

function files(kind: InstructionKind, prefix: string, n: number): InstructionFile[] {
	return Array.from({ length: n }, (_, i) => ({
		rel_path: `${prefix}${String(i + 1).padStart(2, '0')}.md`,
		kind,
		sha256: `${i.toString(16).padStart(2, '0')}a1b2c3d4e5f60718293a4b5c6d7e8f90`,
		bytes: 900 + i * 313
	}));
}

const OMIT_FILES: InstructionFile[] = [
	{
		rel_path: 'CLAUDE.md',
		kind: 'claude_md',
		sha256: 'c1a2b3c4d5e6f708192a3b4c5d6e7f80',
		bytes: 5120
	},
	{
		rel_path: 'AGENTS.md',
		kind: 'agents_md',
		sha256: 'a9b8c7d6e5f40312213a4b5c6d7e8f91',
		bytes: 14800
	},
	...files('rule', '.claude/rules/rule-', 12),
	...files('agent', '.claude/agents/agent-', 14),
	...files('skill', '.claude/skills/skill-', 9)
];

export const PROJECT_STATE: ProjectState = {
	project: {
		id: 3,
		project_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a5b',
		name: 'temet-proxy',
		project_path: '/Users/dev/temet-proxy',
		pinned: true,
		ttl_seconds: null,
		locations: [
			{
				location_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a11',
				machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a01',
				machine_name: 'omit',
				root_path: '/mnt/data/projects/temet/temet-proxy',
				parent_location_uuid: null,
				gone_at: null,
				holds_projects: false,
				default_branch: 'main',
				instruction_files: OMIT_FILES
			},
			{
				location_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a12',
				machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a02',
				machine_name: 'mac',
				root_path: '/Users/dev/projects/temet/mike',
				parent_location_uuid: null,
				gone_at: null,
				holds_projects: true,
				default_branch: 'main',
				instruction_files: OMIT_FILES.filter(
					(f) => f.kind === 'claude_md' || f.kind === 'agents_md'
				)
			},
			{
				location_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a13',
				machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a03',
				machine_name: 'deus',
				root_path: '/home/dev/mike/worktrees/1',
				parent_location_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a14',
				gone_at: null,
				holds_projects: false,
				default_branch: 'main',
				instruction_files: []
			},
			{
				location_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a14',
				machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a03',
				machine_name: 'deus',
				root_path: '/home/dev/mike',
				parent_location_uuid: null,
				gone_at: null,
				holds_projects: false,
				default_branch: null,
				instruction_files: []
			},
			{
				location_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a15',
				machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a02',
				machine_name: 'mac',
				root_path: '/Users/dev/old/temet-proxy',
				parent_location_uuid: null,
				gone_at: '2026-11-20T10:00:00Z',
				holds_projects: false,
				default_branch: 'main',
				instruction_files: []
			}
		],
		checks: {
			test: { command: 'scripts/cx nextest run -p <crate>', set_by: 'operator' },
			build: null,
			lint: { command: 'scripts/lint-rust -p <crate>', set_by: 'operator' }
		}
	},
	sessions_by_location: [
		{ location_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a11', sessions: 212, live_sessions: 6 },
		{ location_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a12', sessions: 48, live_sessions: 0 },
		{ location_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a13', sessions: 9, live_sessions: 1 }
	],
	window_days: 30,
	placement_by_machine: [
		{
			machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a01',
			machine_name: 'omit',
			rows: [
				{ bucket: 'located', reason: 'placed', sessions: 212 },
				{ bucket: 'located', reason: 'misplaced', sessions: 3 },
				{ bucket: 'unresolved', reason: 'transient_folder', sessions: 14 },
				{ bucket: 'operator', reason: 'assigned', sessions: 2 }
			]
		},
		{
			machine_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4a02',
			machine_name: 'mac',
			rows: [
				{ bucket: 'located', reason: 'placed', sessions: 48 },
				{ bucket: 'unresolved', reason: 'no_cwd', sessions: 4 }
			]
		}
	]
};
