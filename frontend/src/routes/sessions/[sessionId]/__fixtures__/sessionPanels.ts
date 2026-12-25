import type { CacheBreaksResponse } from '$lib/api/cacheBreaks';
import type { CodeFindingsResponse } from '$lib/api/codeFindings';
import type { SessionEmbeddingGraph } from '$lib/api/embeddingGraph';
import type { LaunchRow } from '$lib/api/launches';
import type { MailboxEnvelope } from '$lib/api/mailbox';
import type { ConsolidationAction } from '$lib/api/memoryDecisions';
import type { SessionDelivery } from '$lib/api/sessionDelivery';
import type { SessionLessons } from '$lib/api/sessionLessons';
import type { SessionReconcile } from '$lib/api/sessionReconcile';
import type { SessionState } from '$lib/api/state';
import type { LabelListResponse, VocabularyAxis } from '$lib/api/eval';
import type {
	SessionEnrolmentRow,
	SessionEvaluationsEnvelope,
	SteeringVocabulary
} from '$lib/api/steering';
import type { PaginatedFindings } from '$lib/api';
import type { SessionNoteDto } from '$lib/comms/sessionNotes';
import type { SessionThreadsResponse } from '$lib/comms/types';
import type { SessionHead, SteererDto } from '$lib/types';
import { buildLaunchRow } from '$lib/components/__fixtures__/launch';
import { buildCacheBreaksResponse } from '$lib/test-support/cacheBreakFixtures';
import { buildCodeFindingsResponse } from '$lib/test-support/codeFindingsFixtures';
import { VOCABULARY as TURN_VOCABULARY } from '$lib/test-support/evalReviewFixtures';
import { SESSION_STATE } from '$lib/test-support/stateFixtures';

const PROJECT_PATH = '/Users/vimes/projects/temet/temet-proxy';
const LESSON_TEXT =
	'Compose a settings page from SettingsPage, SettingsSection and SettingRow; a route keeps layout only.';
const MODEL_LESSON_TEXT = 'Name the model and the effort on every dispatch.';

function buildDelivery(sessionId: string): SessionDelivery {
	return {
		session_uuid: sessionId,
		generated_at: '2026-06-27T19:11:30Z',
		profile: {
			project: { id: 1, path: PROJECT_PATH, name: 'temet-proxy', resolution: 'git' },
			first_seen: '2026-06-26T17:18:00Z',
			last_seen: '2026-06-27T19:11:00Z',
			models: [
				{ model: 'claude-opus-4-8', request_count: 214, requests_with_manifest: 214 },
				{ model: 'claude-sonnet-4-6', request_count: 65, requests_with_manifest: 63 }
			],
			agents: [
				{
					persona: 'Frontend Development Expert',
					agent_name: 'frontend-developer',
					first_request_id: 234,
					started_at: '2026-06-27T09:30:00Z'
				}
			],
			toggles: [
				{
					key: 'reminders',
					scope: 'session',
					applies: 'new_sessions',
					enabled: true,
					basis: 'session_frozen',
					enabled_now: true,
					changed_since_session_start: false
				}
			],
			limits: {
				inject_lessons: true,
				max_lessons_to_inject: 5,
				max_lessons_per_topic: 3,
				basis: 'current_settings'
			},
			toggle_changes: []
		},
		lessons: [
			{
				lesson_id: 68,
				text: LESSON_TEXT,
				kind: 'convention',
				topic: 'settings',
				stage: 'daily',
				archived_at: null,
				archived_reason: null,
				injection_count: 2,
				first_injected_at: '2026-06-26T17:18:00Z',
				last_injected_at: '2026-06-27T09:30:00Z',
				first_request_id: 201,
				last_request_id: 234,
				lanes: ['primary'],
				personas: []
			},
			{
				lesson_id: 74,
				text: MODEL_LESSON_TEXT,
				kind: 'correction',
				topic: 'delegation',
				stage: 'daily',
				archived_at: null,
				archived_reason: null,
				injection_count: 1,
				first_injected_at: '2026-06-26T17:18:00Z',
				last_injected_at: '2026-06-26T17:18:00Z',
				first_request_id: 201,
				last_request_id: 201,
				lanes: ['primary'],
				personas: []
			}
		],
		topics: [
			{
				topic: 'settings',
				state: 'recalled',
				recall_request_ids: [213],
				delivered_lesson_ids: [68],
				available_project_lessons: 3,
				available_shared_lessons: 0
			}
		],
		recall_injections: [
			{
				request_id: 213,
				recalled_at: '2026-06-26T19:40:00Z',
				topics: ['settings'],
				lesson_count: 1
			}
		],
		skills: [
			{
				name: 'frontend-review',
				state: 'loaded',
				load_count: 1,
				error_count: 0,
				first_request_id: 248,
				last_request_id: 248,
				first_loaded_at: '2026-06-27T11:05:00Z',
				last_loaded_at: '2026-06-27T11:05:00Z'
			}
		],
		recall_tool_calls: [
			{
				tool_name: 'mcp__mike__recall_project_context',
				call_count: 1,
				error_count: 0,
				first_request_id: 201,
				last_request_id: 201,
				first_called_at: '2026-06-26T17:18:10Z',
				last_called_at: '2026-06-26T17:18:10Z'
			}
		],
		injection_stages: [
			{
				stage: 'session_lessons',
				outcome: 'applied',
				reason_code: 'session_lessons_injected',
				request_count: 2,
				first_request_id: 201,
				last_request_id: 234
			},
			{
				stage: 'recall_injector',
				outcome: 'applied',
				reason_code: 'recall_lessons_injected',
				request_count: 1,
				first_request_id: 213,
				last_request_id: 213
			}
		],
		evidence_gaps: []
	};
}

const LESSONS: SessionLessons = {
	injected: [
		{
			lesson_id: 68,
			lesson_text: LESSON_TEXT,
			kind: 'convention',
			injection_count: 2,
			first_injected_at: '2026-06-26T17:18:00Z',
			last_injected_at: '2026-06-27T09:30:00Z'
		},
		{
			lesson_id: 74,
			lesson_text: MODEL_LESSON_TEXT,
			kind: 'correction',
			injection_count: 1,
			first_injected_at: '2026-06-26T17:18:00Z',
			last_injected_at: '2026-06-26T17:18:00Z'
		}
	],
	injected_count: 2,
	recorded: [],
	recorded_count: 0
};

const LABEL_AXES: VocabularyAxis[] = [
	...TURN_VOCABULARY,
	{
		axis: 'session_end',
		subject_kinds: ['session_end'],
		labels: [
			{
				label: 'done',
				sort_order: 1,
				description: 'The session reached a natural end and nothing shows dissatisfaction.'
			},
			{
				label: 'closed_in_frustration',
				sort_order: 2,
				description: 'Corrections or frustration that the final turn did not resolve.'
			},
			{
				label: 'cut_off_neutral',
				sort_order: 3,
				description: 'Work unfinished, but nothing shows frustration.'
			},
			{
				label: 'unclear',
				sort_order: 4,
				description: 'The record cannot support any of the above without guessing.'
			}
		]
	}
];
const NO_LABELS: LabelListResponse = { labels: [], next_before_id: null, verdict_now: null };

function enrolment(
	sessionId: string,
	id: number,
	name: string,
	displayName: string
): SessionEnrolmentRow {
	return {
		enrolment_id: id,
		session_id: '4821',
		session_uuid: sessionId,
		steerer_id: id,
		steerer_name: name,
		steerer_display_name: displayName,
		steerer_enabled: true,
		mode: 'drive',
		authority: 'command',
		enrolled_at: '2026-06-26T17:18:00Z',
		enrolled_by: 'auto',
		disenrolled_at: null
	};
}

const STEERING_VOCABULARY: SteeringVocabulary = { authorities: [], modes: [], verdicts: [] };
const NO_FINDINGS: PaginatedFindings = { findings: [], total: 0, offset: 0, limit: 200 };

/** What each panel under the overview asks for, by the path after `/api/sessions/{id}/`. */
function panelBodies(sessionId: string): Record<string, unknown> {
	const state: SessionState = {
		...SESSION_STATE,
		session: { ...SESSION_STATE.session, session_uuid: sessionId }
	};
	const head: SessionHead = {
		session_id: sessionId,
		prompt_kind_counts: { operator: 15, subagent: 1, title_sidecar: 1 }
	};
	const evaluations: SessionEvaluationsEnvelope = {
		session_uuid: sessionId,
		total_count: 0,
		evaluations: [],
		next_before_id: null
	};
	const enrolments: SessionEnrolmentRow[] = [
		enrolment(sessionId, 6, 'monitor-over-sleep', 'Monitor over sleep'),
		enrolment(sessionId, 17, 'agent-lane-guard', 'Agent-lane guard')
	];
	const notes: SessionNoteDto[] = [];
	const memoryActions: ConsolidationAction[] = [];
	const cacheBreaks: CacheBreaksResponse = buildCacheBreaksResponse({ session_id: sessionId });
	const reconcile: SessionReconcile = {
		available: true,
		reason: null,
		report: {
			session: sessionId,
			continues: null,
			mod_steps: 277,
			wire_requests: 279,
			matched: 277,
			only_in_mod: [],
			only_on_wire: [
				{ request_id: '221', origin: 'title_sidecar', model: 'claude-haiku-4-5', usage: null },
				{ request_id: '222', origin: 'quota_probe', model: 'claude-haiku-4-5', usage: null }
			],
			only_on_wire_by_origin: { title_sidecar: 1, quota_probe: 1 }
		}
	};
	const related: SessionEmbeddingGraph = {
		session_id: sessionId,
		embedding: { present: false, reason: 'no_embedded_turns' },
		nodes: [],
		edges: []
	};
	const messages: MailboxEnvelope = { session_id: sessionId, inbox: [], outbox: [] };
	const threads: SessionThreadsResponse = {
		threads: [
			{
				thread_uuid: '0193a1b2-7c4d-7e5f-8a9b-0c1d2e3f4b01',
				subject: 'WorkerCard is ready for the workers page',
				created_at: '2026-06-27T11:20:00Z',
				last_message_at: '2026-06-27T11:32:00Z',
				resolved_at: null,
				created_by_session_uuid: sessionId,
				participants: [],
				tags: [],
				message_count: 2,
				unread_count: 0,
				worst_delivery_state: 'delivered',
				has_stale_pending: false,
				project: null,
				fleet: null
			}
		],
		total_count: 1
	};
	return {
		state,
		head,
		enrolments,
		evaluations,
		notes,
		'memory-actions': memoryActions,
		lessons: LESSONS,
		'cache-breaks': cacheBreaks,
		delivery: buildDelivery(sessionId),
		reconcile,
		'embedding-graph': related,
		messages,
		threads
	};
}

function otherBodies(sessionId: string): Record<string, unknown> {
	const codeFindings: CodeFindingsResponse = buildCodeFindingsResponse();
	const steerers: SteererDto[] = [];
	const launch: LaunchRow = buildLaunchRow({
		id: 88,
		session_uuid: sessionId,
		folder: PROJECT_PATH,
		repo_root: PROJECT_PATH,
		prompt_present: true,
		opened: true,
		delivered: true,
		confirmed: true,
		result: 'success',
		created_at: '2026-06-26T17:17:40Z',
		opened_at: '2026-06-26T17:17:44Z'
	});
	return {
		'/api/code-findings': codeFindings,
		'/api/diagnostics/findings': NO_FINDINGS,
		'/api/steerers': steerers,
		'/api/steering/vocabulary': STEERING_VOCABULARY,
		'/api/eval/vocabulary': { axes: LABEL_AXES },
		'/api/eval/labels': NO_LABELS,
		[`/api/launches/${sessionId}`]: launch
	};
}

const json = (body: unknown): Response =>
	new Response(JSON.stringify(body), {
		status: 200,
		headers: { 'content-type': 'application/json' }
	});

/** Answers the overview's panels in front of the fetch already stubbed; every other request goes on to it. */
export function stubSessionPanelsFetch(sessionId: string): void {
	const inner = globalThis.fetch;
	const panels = panelBodies(sessionId);
	const others = otherBodies(sessionId);
	const prefix = `/api/sessions/${sessionId}/`;
	globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
		const url =
			typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url;
		const { pathname } = new URL(url, 'http://localhost');
		if (pathname in others) return json(others[pathname]);
		if (pathname.startsWith(prefix)) {
			const panel = pathname.slice(prefix.length);
			if (panel in panels) return json(panels[panel]);
		}
		return inner(input, init);
	}) as typeof fetch;
}
