<script module lang="ts">
	import { stubTimeSpentFetch } from '$lib/components/__fixtures__/timeSpent';
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import { PAGE_VIEWPORT, expectBesideNav } from '../__harness__/PageBesideNav.svelte';
	import SessionDetailRouteHarness from './__harness__/SessionDetailRouteHarness.svelte';
	import { stubSessionPanelsFetch } from './__fixtures__/sessionPanels';
	import type {
		ModelTokenUsage,
		OperatorTurnDto,
		RequestSummary,
		SessionDetail,
		SessionSummary,
		ToolUseDto,
		ToolUsesResponse
	} from '$lib/types';
	import { ApiError } from '$lib/api';
	import { stubSessionOverviewFetch } from '$lib/components/__fixtures__/bandBodies';
	import {
		buildMockDetailStore,
		buildMockSessionListStore,
		stubFetch404,
		stubFetchError,
		stubFetchPending
	} from '$lib/test-support';
	import { invalidateSessionToolUses } from '$lib/stores/cache/sessionToolUses.svelte';
	import { closeDrawer, shellState } from '$lib/stores/shellState.svelte';
	import { createSessionFlowStore } from '$lib/session-flow/sessionFlowStore.svelte';
	import { createSessionFlowLiveAdapter } from '$lib/session-flow/liveAdapter';
	import { ProxyEventStream } from '$lib/ws.svelte';
	import type { FetchSessionFlowPage } from '$lib/api/sessionFlow';
	import type { SessionFlowPage } from '$lib/api/generated/SessionFlowPage';
	import type { SessionFlowActor } from '$lib/api/generated/SessionFlowActor';
	import type { SessionFlowActivity } from '$lib/api/generated/SessionFlowActivity';
	import {
		flowActor,
		flowActivity,
		flowCoverage,
		flowTime
	} from '$lib/session-flow/__fixtures__/sessionFlow';

	const STORY_SESSION_ID = 'f1c8a2d0-7b4e-4a90-b3c2-9d5e8a1f6c20';
	const SESSION_FIRST_SEEN = '2026-06-26T17:18:00Z';
	const SESSION_LAST_SEEN = '2026-06-27T19:11:00Z';
	const KICKOFF_PROMPT =
		'The http://localhost:9990/settings page has a lot of settings that are no ' +
		'longer consistent. We need to break the settings page into more settings ' +
		'components. First target is to move the workers to a separate page — steerers, ' +
		'background workers, the "LLM model global" toggle. The OpenRouter API key is ' +
		'below the steerer toggle, which is wrong. We need a reusable component for ' +
		'defining a worker/agent: the top shows what the worker is, then lets the user ' +
		'enable/disable it; if disabled, the model selection collapses.';

	const NARRATIVE =
		'The settings page held the steerer, worker and model settings in one list. This session moved ' +
		'the workers to `/settings/workers`, built a card that shows what a worker is and hides its ' +
		'model while it is off, and moved the OpenRouter key into the steerer card.\n\n' +
		'The navigation, the style guide and the migration behind the switches followed. The last ' +
		'request checks the new page in the browser.';

	function buildSummary(overrides: Partial<SessionSummary> = {}): SessionSummary {
		return {
			id: STORY_SESSION_ID,
			project: '/Users/vimes/projects/temet/temet-proxy',
			project_id: 1,
			cwd: '/Users/vimes/projects/temet/temet-proxy',
			project_resolution: 'git',
			first_seen: SESSION_FIRST_SEEN,
			last_seen: SESSION_LAST_SEEN,
			request_count: 279,
			models: ['claude-opus-4-8', 'claude-sonnet-4-6', 'claude-haiku-4-5'],
			last_status: 'Complete',
			title: 'Reorganize settings nav and routes',
			pinned: false,
			...overrides
		};
	}

	function buildRequest(overrides: {
		id: number;
		status?: string;
		model?: string;
		created_at?: string;
		completed_at?: string | null;
		path?: string;
		method?: string;
		message_count?: number;
		turn_origin?: RequestSummary['turn_origin'];
		subagent_persona?: string | null;
		human_prompt?: string;
	}): RequestSummary {
		return {
			id: overrides.id,
			method: overrides.method ?? 'POST',
			path: overrides.path ?? '/v1/messages',
			model: overrides.model ?? 'claude-opus-4-8',
			status: overrides.status ?? 'Complete',
			is_streaming: overrides.status === 'Streaming',
			message_count: overrides.message_count ?? 4,
			max_tokens: null,
			created_at: overrides.created_at ?? '2026-06-26T17:18:00Z',
			completed_at:
				overrides.completed_at !== undefined ? overrides.completed_at : '2026-06-26T17:18:25Z',
			session_id: STORY_SESSION_ID,
			project: '/Users/vimes/projects/temet/temet-proxy',
			human_prompt: overrides.human_prompt ?? KICKOFF_PROMPT,
			turn_type: 'user_prompt',
			turn_origin: overrides.turn_origin ?? 'primary',
			subagent_persona: overrides.subagent_persona ?? null,
			response_tool_count: 0,
			response_tools_used: [],
			tool_names: []
		};
	}

	function buildDetail(
		requests: RequestSummary[],
		overrides: Partial<SessionDetail> = {}
	): SessionDetail {
		return {
			summary: buildSummary({ request_count: requests.length }),
			requests,
			total_requests: requests.length,
			offset: 0,
			limit: 50,
			...overrides
		};
	}

	const MODEL_USAGE: ModelTokenUsage[] = [
		{
			model: 'claude-opus-4-8',
			response_count: 184,
			input_tokens: 41_200,
			output_tokens: 312_400,
			cache_read_tokens: 38_600_000,
			cache_write_tokens: 1_840_000
		},
		{
			model: 'claude-sonnet-4-6',
			response_count: 81,
			input_tokens: 18_900,
			output_tokens: 96_700,
			cache_read_tokens: 9_120_000,
			cache_write_tokens: 604_000
		},
		{
			model: 'claude-haiku-4-5',
			response_count: 14,
			input_tokens: 6_300,
			output_tokens: 2_100,
			cache_read_tokens: 0,
			cache_write_tokens: 0
		}
	];
	const tokens = (key: Exclude<keyof ModelTokenUsage, 'model'>): number =>
		MODEL_USAGE.reduce((sum, row) => sum + row[key], 0);

	const DEFAULT_REQUESTS: RequestSummary[] = [
		buildRequest({
			id: 201,
			message_count: 4,
			created_at: '2026-06-26T17:18:00Z',
			completed_at: '2026-06-26T17:18:24Z'
		}),
		buildRequest({
			id: 207,
			model: 'claude-sonnet-4-6',
			message_count: 14,
			created_at: '2026-06-26T18:02:00Z',
			completed_at: '2026-06-26T18:02:27Z',
			human_prompt:
				'Move the steerer + background-worker toggles out of the main settings page into /settings/workers.'
		}),
		buildRequest({
			id: 213,
			message_count: 26,
			created_at: '2026-06-26T19:40:00Z',
			completed_at: '2026-06-26T19:40:23Z',
			human_prompt:
				'Build the reusable WorkerCard component — header, enable/disable, collapsing model select.'
		}),
		buildRequest({
			id: 221,
			model: 'claude-haiku-4-5',
			message_count: 32,
			created_at: '2026-06-26T20:15:00Z',
			completed_at: '2026-06-26T20:15:22Z',
			turn_origin: 'title_sidecar',
			human_prompt: '(title sidecar)'
		}),
		buildRequest({
			id: 234,
			message_count: 48,
			turn_origin: 'subagent',
			subagent_persona: 'frontend-developer',
			created_at: '2026-06-27T09:30:00Z',
			completed_at: '2026-06-27T09:30:26Z',
			human_prompt: 'Build WorkerCard component + story'
		}),
		buildRequest({
			id: 240,
			model: 'claude-haiku-4-5-20251001',
			message_count: 12,
			turn_origin: 'subagent',
			subagent_persona: 'release-tooling-developer',
			created_at: '2026-06-27T10:10:00Z',
			completed_at: '2026-06-27T10:10:21Z',
			human_prompt: 'Compare the settings routes with their docs'
		}),
		buildRequest({
			id: 248,
			message_count: 60,
			created_at: '2026-06-27T11:05:00Z',
			completed_at: '2026-06-27T11:05:25Z',
			human_prompt:
				'The OpenRouter API key field is below the steerer toggle — move it into the steerer card where it belongs.'
		}),
		buildRequest({
			id: 259,
			model: 'claude-sonnet-4-6',
			message_count: 72,
			created_at: '2026-06-27T14:20:00Z',
			completed_at: '2026-06-27T14:20:24Z',
			human_prompt:
				'Wire the new /settings/workers route into the settings nav and add the LlmModelGlobalControl.'
		}),
		buildRequest({
			id: 268,
			message_count: 84,
			created_at: '2026-06-27T16:48:00Z',
			completed_at: '2026-06-27T16:48:28Z',
			human_prompt:
				'Update the style guide with the WorkerCard pattern and the collapsing-model-select behaviour.'
		}),
		buildRequest({
			id: 275,
			message_count: 92,
			created_at: '2026-06-27T18:30:00Z',
			completed_at: '2026-06-27T18:30:23Z',
			human_prompt:
				'Add the settings-workers migration and the crates/mike settings module that backs the toggles.'
		}),
		buildRequest({
			id: 279,
			status: 'Streaming',
			message_count: 98,
			created_at: '2026-06-27T19:11:00Z',
			completed_at: null,
			human_prompt:
				'Run the frontend gate and confirm the workers page renders the WorkerCards with collapsing model selects.'
		})
	];

	const PROJECT = '/Users/vimes/projects/temet/temet-proxy';
	const SETTINGS_WRITE_FILES: string[] = [
		'frontend/src/routes/settings/+page.svelte',
		'frontend/src/routes/settings/+layout.svelte',
		'frontend/src/routes/settings/workers/+page.svelte',
		'frontend/src/routes/settings/workers/+page.ts',
		'frontend/src/lib/components/settings/WorkerCard.svelte',
		'frontend/src/lib/components/settings/WorkerCard.stories.svelte',
		'frontend/src/lib/components/settings/SteererToggle.svelte',
		'frontend/src/lib/components/settings/BackgroundWorkerSection.svelte',
		'frontend/src/lib/components/settings/LlmModelGlobalControl.svelte',
		'frontend/src/lib/components/settings/OpenRouterKeyField.svelte',
		'frontend/src/lib/components/settings/SettingsNav.svelte',
		'frontend/src/lib/api/settings.ts',
		'frontend/src/lib/stores/settings.svelte.ts',
		'frontend/src/lib/types.ts',
		'docs/frontend/STYLE_GUIDE.md',
		'docs/frontend/style/component-patterns.md',
		'crates/mike-base/src/settings/mod.rs',
		'crates/mike/src/settings/workers.rs',
		'crates/mike/src/settings/llm_model.rs',
		'crates/mike/src/api/handlers.rs',
		'migrations/20260627090000_settings_workers.sql',
		'frontend/src/routes/settings/workers/page.test.ts'
	];

	/** What the session handed to agents, repeated in this order for as many as a story asks for. */
	const DISPATCHES: [subagentType: string, description: string][] = [
		['frontend-developer', 'Build WorkerCard component + story'],
		['rust-developer', 'Add the workers settings module and its migration'],
		['frontend-developer', 'Move the OpenRouter key into the steerer card'],
		['ui-designer', 'Check the workers page against the settings page'],
		['Explore', 'Find every read of the global model toggle'],
		['frontend-developer', 'Collapse the model select of a disabled worker'],
		['release-tooling-developer', 'Compare the settings routes with their docs']
	];

	function buildSettingsToolUses(sessionId: string, dispatches: number): ToolUsesResponse {
		const rows: ToolUseDto[] = SETTINGS_WRITE_FILES.map((file) => `${PROJECT}/${file}`).map(
			(file_path, i) => ({
				request_id: 213 + i,
				session_id: sessionId,
				created_at: '2026-06-27T09:31:00Z',
				tool_id: `toolu_settings_write_${i.toString().padStart(3, '0')}`,
				tool_name: file_path.endsWith('.svelte') || file_path.endsWith('.ts') ? 'Edit' : 'Write',
				input: { file_path },
				file_path,
				ord: 0
			})
		);
		for (let i = 0; i < dispatches; i++) {
			const [subagent_type, description] = DISPATCHES[i % DISPATCHES.length]!;
			rows.push({
				request_id: 234 + i,
				session_id: sessionId,
				created_at: '2026-06-27T09:30:00Z',
				tool_id: `toolu_settings_agent_${i.toString().padStart(3, '0')}`,
				tool_name: 'Agent',
				input: { subagent_type, description },
				file_path: null,
				ord: 0
			});
		}
		return { session_id: sessionId, total_count: rows.length, offset: 0, limit: 1000, rows };
	}

	const OUTCOME_MIX: OperatorTurnDto['outcome'][] = [
		'accepted',
		'accepted',
		'accepted',
		'accepted',
		'accepted',
		'accepted',
		'corrected',
		'corrected',
		'corrected',
		'corrected',
		'corrected',
		'corrected',
		'abandoned',
		'abandoned',
		'unknown'
	];

	const TURN_FILES_TOUCHED: string[] = [
		'frontend/src/routes/settings/+page.svelte',
		'frontend/src/routes/settings/workers/+page.svelte',
		'frontend/src/lib/components/settings/WorkerCard.svelte'
	];

	function buildSettingsOperatorTurns(sessionId: string): OperatorTurnDto[] {
		return OUTCOME_MIX.map((outcome, i) => ({
			turn_id: i + 1,
			session_id: sessionId,
			project_id: 1,
			start_request_id: 201 + i * 5,
			end_request_id: 205 + i * 5,
			start_request_number: 1 + i * 5,
			end_request_number: 5 + i * 5,
			user_prompt: `Settings-refactor turn ${i + 1}: split a settings concern into its own component/route.`,
			final_assistant_text: `Completed turn ${i + 1} of the settings reorganization.`,
			tool_call_count: 8,
			tool_error_count: 0,
			files_touched: TURN_FILES_TOUCHED,
			tools_used: ['Read', 'Edit', 'Write'],
			agents_dispatched: i === 4 ? [{ subagent_type: 'frontend-developer', count: 1 }] : [],
			weasel_findings_count: 0,
			total_input_tokens: 42000,
			total_output_tokens: 3800,
			duration_ms: 132000,
			outcome,
			outcome_evidence: null,
			classified_at: '2026-06-27T19:11:00Z',
			created_at: '2026-06-26T17:18:00Z',
			updated_at: '2026-06-27T19:11:00Z'
		}));
	}

	const DEFAULT_OPERATOR_TURNS = buildSettingsOperatorTurns(STORY_SESSION_ID);

	function buildFlowFetchPage(sessionId: string): FetchSessionFlowPage {
		return async ({ component }) => {
			const primary = component === 'requests';
			const page: SessionFlowPage = {
				version: 1,
				session_id: sessionId,
				availability: {
					eligible: { capture_version: 1, admitted_at: flowTime(0), producer: 'claude_code' }
				},
				actors: primary
					? [
							flowActor('root', {
								kind: 'session',
								session_id: sessionId,
								label: 'Reorganize settings nav and routes'
							}),
							flowActor('dispatch-234', {
								kind: 'unresolved_dispatch',
								session_id: sessionId,
								label: 'frontend-developer',
								producer_id: null
							}),
							flowActor('worker-234', {
								session_id: sessionId,
								label: 'frontend-developer',
								producer_id: 'worker-234',
								parent_actor_id: 'dispatch-234'
							})
						]
					: [],
				activities: primary
					? [
							flowActivity('requests:201:started', {
								actor_id: 'root',
								occurred_at: flowTime(0),
								ended_at: flowTime(24000),
								source: {
									table: 'requests',
									row_id: '201',
									session_id: sessionId,
									request_id: '201',
									detail_href: '/api/requests/201'
								}
							}),
							flowActivity('dispatches:234:started', {
								kind: 'dispatches',
								actor_id: 'dispatch-234',
								occurred_at: flowTime(5000),
								ended_at: flowTime(18000),
								source: {
									table: 'agent_dispatches',
									row_id: '234',
									session_id: sessionId,
									request_id: '234',
									detail_href: null
								},
								metadata: {
									...flowActivity().metadata,
									agent_name: 'frontend-developer',
									dispatch_description: 'Build WorkerCard component + story'
								}
							}),
							flowActivity('requests:234:started', {
								actor_id: 'worker-234',
								occurred_at: flowTime(6000),
								ended_at: flowTime(18000),
								source: {
									table: 'requests',
									row_id: '234',
									session_id: sessionId,
									request_id: '234',
									detail_href: '/api/requests/234'
								}
							})
						]
					: [],
				relationships: [],
				coverage: flowCoverage({ component, exhausted: true }),
				next_cursor: null
			};
			return page;
		};
	}

	const emptyFlowPage: FetchSessionFlowPage = async ({ sessionId, component }) => ({
		version: 1,
		session_id: sessionId,
		availability: {
			eligible: { capture_version: 1, admitted_at: flowTime(0), producer: 'claude_code' }
		},
		actors: [],
		activities: [],
		relationships: [],
		coverage: flowCoverage({ component, exhausted: true }),
		next_cursor: null
	});

	function failedFlowPage(message: string, status: number): FetchSessionFlowPage {
		return async ({ sessionId }) => {
			throw new ApiError(message, status, `/api/sessions/${sessionId}/flow`);
		};
	}

	/** A session with its requests, answered the way the inspect API answers the whole page. */
	function stubSession(requests: RequestSummary[], summary: SessionSummary, dispatches = 4): void {
		const turns = requests.length > 0 ? DEFAULT_OPERATOR_TURNS : [];
		stubSessionOverviewFetch({
			sessionId: STORY_SESSION_ID,
			requests,
			kickoffRequestId: DEFAULT_REQUESTS[0]!.id,
			kickoffUserPrompt: KICKOFF_PROMPT,
			summary,
			toolUses:
				requests.length > 0
					? buildSettingsToolUses(STORY_SESSION_ID, dispatches)
					: { session_id: STORY_SESSION_ID, total_count: 0, offset: 0, limit: 1000, rows: [] },
			operatorTurns: turns
		});
		// Every story shows the same session, so an earlier story's tool uses must not answer for it.
		invalidateSessionToolUses(STORY_SESSION_ID);
		stubTimeSpentFetch();
		stubSessionPanelsFetch(STORY_SESSION_ID);
		// The page remembers which panels were opened; each run starts as a first visit.
		localStorage.clear();
	}

	const PINNED_DETAIL = buildDetail(DEFAULT_REQUESTS, {
		summary: buildSummary({ pinned: true, request_count: 279 }),
		total_requests: 279
	});

	const SLOW_PAGE = { timeout: 5000 };
	const SCALE_WORKER_COUNT = 32;
	const scaleRecoveryRecovered = { current: false };
	/** The recovered answer waits for this, so the story can see the page load. */
	let recoveredAnswer = Promise.resolve();

	function buildScaleWorkers(
		sessionId: string,
		count: number
	): { actors: SessionFlowActor[]; activities: SessionFlowActivity[] } {
		const actors = Array.from({ length: count }, (_, i) =>
			flowActor(`worker-${i}`, {
				session_id: sessionId,
				label: `Worker ${i}`,
				producer_id: `worker-${i}`
			})
		);
		const activities = Array.from({ length: count }, (_, i) =>
			flowActivity(`requests:${300 + i}:started`, {
				actor_id: `worker-${i}`,
				occurred_at: flowTime(0),
				ended_at: flowTime(24000),
				source: {
					table: 'requests',
					row_id: String(300 + i),
					session_id: sessionId,
					request_id: String(300 + i),
					detail_href: `/api/requests/${300 + i}`
				}
			})
		);
		return { actors, activities };
	}

	function buildScaleRecoveryFlowFetchPage(sessionId: string): FetchSessionFlowPage {
		return async ({ component }) => {
			if (scaleRecoveryRecovered.current) await recoveredAnswer;
			const primary = component === 'requests';
			const workerCount = scaleRecoveryRecovered.current
				? SCALE_WORKER_COUNT + 1
				: SCALE_WORKER_COUNT;
			const { actors, activities } = buildScaleWorkers(sessionId, workerCount);
			const page: SessionFlowPage = {
				version: 1,
				session_id: sessionId,
				availability: {
					eligible: { capture_version: 1, admitted_at: flowTime(0), producer: 'claude_code' }
				},
				actors: primary
					? [
							flowActor('root', {
								kind: 'session',
								session_id: sessionId,
								label: 'Reorganize settings nav and routes'
							}),
							...actors
						]
					: [],
				activities: primary ? activities : [],
				relationships: [],
				coverage: flowCoverage({ component, exhausted: true }),
				next_cursor: null
			};
			return page;
		};
	}

	const scaleRecoveryFlowStore = createSessionFlowStore({
		fetchPage: buildScaleRecoveryFlowFetchPage(STORY_SESSION_ID)
	});

	/** The panels under the overview, in the page's order, each with text it shows once open. */
	const PANELS: [title: string, shows: string][] = [
		['Session controls', 'Agent-lane guard'],
		['Where the time went', 'Slowest commands'],
		['Flagged responses 0 findings', 'No findings for this session.'],
		['Tool uses', 'crates/mike-base/src/settings/mod.rs'],
		['Code findings', 'scripts/deploy-proxy.sh'],
		['Memory actions', 'No memory actions recorded for this session yet.'],
		['Lessons touching this session', 'Compose a settings page from SettingsPage'],
		['Prompt cache', 'Session id reminder'],
		['What the session holds now', '#3902'],
		['What mike delivered', 'frontend-review'],
		['Claude Code steps and captured requests', 'Every step matched a captured request.'],
		['Related sessions', 'This session has no embedding yet'],
		['Launch', 'herdr'],
		['Mailbox', 'WorkerCard is ready for the workers page']
	];

	/** The same requests without the agents' own, so no agent's model is known. */
	const WITHOUT_AGENT_MODELS = DEFAULT_REQUESTS.filter((r) => r.turn_origin !== 'subagent');

	const AGENTS_DETAIL = buildDetail(WITHOUT_AGENT_MODELS, {
		summary: buildSummary({ request_count: 279 }),
		total_requests: 279
	});

	const agentsPanel = (canvasElement: HTMLElement): HTMLElement | null =>
		canvasElement.querySelector<HTMLElement>('.s-tg-agents');

	/** Every dispatch is listed, and the panel ends where its list does. */
	async function expectAgents(canvasElement: HTMLElement, count: number): Promise<void> {
		await waitFor(() =>
			expect(agentsPanel(canvasElement)?.querySelectorAll('.s-dispatch-link')).toHaveLength(count)
		);
		const panel = agentsPanel(canvasElement)!;
		const cells = panel.querySelectorAll('.s-agent-model').length;
		const unknown = panel.querySelectorAll('.s-agent-model-unknown').length;
		// Where no agent's model is known, no column of dashes stands in for it.
		await expect(cells === 0 || unknown < cells).toBe(true);
		const ends = Array.from(panel.querySelectorAll('.s-dispatch-item'), (item) =>
			Math.round(item.getBoundingClientRect().bottom)
		);
		await expect(panel.getBoundingClientRect().bottom - Math.max(...ends)).toBeLessThan(24);
	}

	const { Story } = defineMeta({
		title: 'Routes/Sessions/Detail',
		component: SessionDetailRouteHarness,
		tags: ['autodocs'],
		...PAGE_VIEWPORT,
		argTypes: {
			detailStore: { control: false },
			sessionStore: { control: false }
		}
	});
</script>

<Story
	name="Default"
	args={{
		detailStore: buildMockDetailStore({
			detail: buildDetail(DEFAULT_REQUESTS, {
				summary: buildSummary({
					request_count: 279,
					narrative_overview: NARRATIVE,
					launcher: 'temet_work',
					launched_for: { issue: 'temet-ai/mike#629', stage: 'review', role: 'reviewer' }
				}),
				total_requests: 279,
				model_breakdown: MODEL_USAGE.map(({ model, response_count }) => ({
					model,
					count: response_count
				})),
				token_usage: {
					input_tokens: tokens('input_tokens'),
					output_tokens: tokens('output_tokens'),
					cache_read_tokens: tokens('cache_read_tokens'),
					cache_write_tokens: tokens('cache_write_tokens'),
					response_count: tokens('response_count'),
					by_model: MODEL_USAGE
				}
			}),
			hasOlder: true,
			operatorTurns: DEFAULT_OPERATOR_TURNS
		}),
		sessionStore: buildMockSessionListStore({
			sessions: [buildSummary({ title: 'Reorganize settings nav and routes' })]
		}),
		flowStore: createSessionFlowStore({ fetchPage: buildFlowFetchPage(STORY_SESSION_ID) })
	}}
	loaders={[
		async () => {
			stubSession(DEFAULT_REQUESTS, buildSummary({ request_count: 279 }));
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL(`http://localhost/sessions/${STORY_SESSION_ID}`),
					params: { sessionId: STORY_SESSION_ID }
				}
			}
		}
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expectBesideNav(canvasElement);
		await expect(canvas.getByRole('heading', { name: 'Requests' })).toBeVisible();
		await expect(
			canvasElement.querySelector('[data-slot="session-origin"]')?.textContent?.replace(/\s+/g, ' ')
		).toContain('Started by temet-work · mike#629 review (reviewer)');
		await waitFor(() =>
			expect(canvasElement.querySelector('[data-slot="time-spent-summary"]')?.textContent).toBe(
				'108 h model · 116 h 12 min waiting'
			)
		);

		await expectAgents(canvasElement, 4);

		const list = canvasElement.querySelector<HTMLElement>('[data-slot="session-mechanisms"]')!;
		for (const [title, shows] of PANELS) {
			const toggle = await within(list).findByRole('button', { name: title });
			const panel = toggle.closest<HTMLElement>('.dsc-card, .sab-wrapper')!;
			// Prompt cache opens by itself when the session has breaks; every other panel starts closed.
			const startsOpen = title === 'Prompt cache';
			await expect(toggle).toHaveAttribute('aria-expanded', String(startsOpen));
			if (startsOpen) await userEvent.click(toggle);
			await expect(toggle).toHaveAttribute('aria-expanded', 'false');
			await userEvent.click(toggle);
			await expect(toggle).toHaveAttribute('aria-expanded', 'true');
			await waitFor(() => expect(panel.textContent).toContain(shows));
			await expect(within(panel).queryByRole('alert')).toBeNull();
			if (!startsOpen) await userEvent.click(toggle);
		}

		const turn201 = canvasElement.querySelector('[data-band-id="201"]');
		if (!turn201) throw new Error('Turn card for the kickoff request (201) did not render');
		// On a narrow card a closed turn shows no view request; open it first.
		const closedToggle = within(turn201 as HTMLElement).queryAllByRole('button', {
			name: /^Expand operator turn/
		})[0];
		if (closedToggle) await userEvent.click(closedToggle);
		await userEvent.click(
			await within(turn201 as HTMLElement).findByRole('button', { name: 'view request' })
		);

		await waitFor(() => {
			expect(shellState.drawerBandId).toBe(201);
			expect(shellState.drawerKind).toBe('request');
		});

		await waitFor(() => expect(canvas.getByText('Session flow')).toBeInTheDocument());
		await waitFor(() => expect(canvas.getByText('Request')).toBeInTheDocument());

		await expect(canvas.getByRole('heading', { name: 'Requests' })).toBeVisible();

		closeDrawer();
		await waitFor(() =>
			expect(within(document.body).queryByRole('dialog')).not.toBeInTheDocument()
		);

		// Leave the page as it opens: every turn listed, from the top.
		await userEvent.click(canvas.getByRole('button', { name: 'Show all requests' }));
		await expect(canvas.queryByText(/Couldn't load|could not be loaded/)).toBeNull();
		window.scrollTo(0, 0);
	}}
/>

<Story
	name="Empty"
	args={{
		detailStore: buildMockDetailStore({ detail: buildDetail([]) }),
		sessionStore: buildMockSessionListStore({
			sessions: [buildSummary({ pinned: false, title: null })]
		}),
		flowStore: createSessionFlowStore({ fetchPage: emptyFlowPage })
	}}
	loaders={[
		async () => {
			stubSession([], buildSummary({ request_count: 0 }));
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL(`http://localhost/sessions/${STORY_SESSION_ID}`),
					params: { sessionId: STORY_SESSION_ID }
				}
			}
		}
	}}
/>

<Story
	name="Loading"
	args={{
		detailStore: buildMockDetailStore({ detail: null, loading: true }),
		sessionStore: buildMockSessionListStore({
			sessions: [buildSummary({ pinned: false, title: null })]
		}),
		flowStore: createSessionFlowStore({ fetchPage: () => new Promise(() => {}) })
	}}
	loaders={[
		async () => {
			stubFetchPending();
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL(`http://localhost/sessions/${STORY_SESSION_ID}`),
					params: { sessionId: STORY_SESSION_ID }
				}
			}
		}
	}}
/>

<Story
	name="Error"
	args={{
		detailStore: buildMockDetailStore({
			detail: null,
			error: 'Failed to fetch session: connection refused'
		}),
		sessionStore: buildMockSessionListStore({
			sessions: [buildSummary({ pinned: false, title: null })]
		}),
		flowStore: createSessionFlowStore({ fetchPage: failedFlowPage('connection refused', 503) })
	}}
	loaders={[
		async () => {
			stubFetchError('connection refused');
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL(`http://localhost/sessions/${STORY_SESSION_ID}`),
					params: { sessionId: STORY_SESSION_ID }
				}
			}
		}
	}}
/>

<Story
	name="NotFound"
	args={{
		detailStore: buildMockDetailStore({ detail: null, notFound: true }),
		sessionStore: buildMockSessionListStore({
			sessions: [buildSummary({ pinned: false, title: null })]
		}),
		flowStore: createSessionFlowStore({
			fetchPage: failedFlowPage('Flow request failed (404)', 404)
		})
	}}
	loaders={[
		async () => {
			stubFetch404();
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL(`http://localhost/sessions/${STORY_SESSION_ID}`),
					params: { sessionId: STORY_SESSION_ID }
				}
			}
		}
	}}
/>

<Story
	name="Pinned"
	args={{
		detailStore: buildMockDetailStore({ detail: PINNED_DETAIL }),
		sessionStore: buildMockSessionListStore({
			sessions: [buildSummary({ pinned: true, title: 'Auth module test suite' })]
		}),
		flowStore: createSessionFlowStore({ fetchPage: buildFlowFetchPage(STORY_SESSION_ID) })
	}}
	loaders={[
		async () => {
			stubSession(DEFAULT_REQUESTS, buildSummary({ request_count: 279 }));
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL(`http://localhost/sessions/${STORY_SESSION_ID}`),
					params: { sessionId: STORY_SESSION_ID }
				}
			}
		}
	}}
/>

<Story
	name="WithoutAgents"
	args={{
		detailStore: buildMockDetailStore({
			detail: AGENTS_DETAIL,
			operatorTurns: DEFAULT_OPERATOR_TURNS
		}),
		sessionStore: buildMockSessionListStore({ sessions: [buildSummary()] }),
		flowStore: createSessionFlowStore({ fetchPage: buildFlowFetchPage(STORY_SESSION_ID) })
	}}
	loaders={[
		async () => {
			stubSession(DEFAULT_REQUESTS, buildSummary({ request_count: 279 }), 0);
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL(`http://localhost/sessions/${STORY_SESSION_ID}`),
					params: { sessionId: STORY_SESSION_ID }
				}
			}
		}
	}}
	play={async ({ canvasElement }) => {
		const tree = await within(canvasElement).findByRole('tree', { name: 'Changed files' });
		await expect(agentsPanel(canvasElement)).toBeNull();

		// The folders stand in two columns, and none moves when another one opens.
		const places = (): [path: string | undefined, left: number][] =>
			Array.from(tree.querySelectorAll<HTMLElement>('.fc-column > ul > li > button'), (folder) => [
				folder.dataset.folderPath,
				folder.getBoundingClientRect().left
			]);
		const closed = within(tree).getByRole('treeitem', {
			name: /^Expand folder .*frontend\/src\/lib$/
		});
		const top = closed.offsetTop;
		const before = places();
		await expect(new Set(before.map(([, left]) => left)).size).toBeGreaterThan(1);
		await userEvent.click(closed);
		await expect(closed).toHaveAttribute('aria-expanded', 'true');
		await expect(closed.offsetTop).toBe(top);
		await expect(places()).toEqual(expect.arrayContaining(before));
		await userEvent.click(closed);
		closed.blur();
	}}
/>

<Story
	name="FortyAgents"
	args={{
		detailStore: buildMockDetailStore({
			detail: AGENTS_DETAIL,
			operatorTurns: DEFAULT_OPERATOR_TURNS
		}),
		sessionStore: buildMockSessionListStore({ sessions: [buildSummary()] }),
		flowStore: createSessionFlowStore({ fetchPage: buildFlowFetchPage(STORY_SESSION_ID) })
	}}
	loaders={[
		async () => {
			stubSession(WITHOUT_AGENT_MODELS, buildSummary({ request_count: 279 }), 40);
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL(`http://localhost/sessions/${STORY_SESSION_ID}`),
					params: { sessionId: STORY_SESSION_ID }
				}
			}
		}
	}}
	play={async ({ canvasElement }) => {
		await expectAgents(canvasElement, 40);
		await expect(agentsPanel(canvasElement)!.querySelector('.s-agent-model')).toBeNull();
		const last = Array.from(canvasElement.querySelectorAll<HTMLElement>('.s-dispatch-link')).at(
			-1
		)!;
		last.focus();
		await expect(last).toHaveFocus();
		last.blur();
	}}
/>

<Story
	name="FlowScaleRecovery"
	args={{
		detailStore: buildMockDetailStore({
			detail: buildDetail(DEFAULT_REQUESTS, {
				summary: buildSummary({ request_count: DEFAULT_REQUESTS.length }),
				total_requests: DEFAULT_REQUESTS.length
			}),
			operatorTurns: DEFAULT_OPERATOR_TURNS
		}),
		sessionStore: buildMockSessionListStore({
			sessions: [buildSummary({ title: 'Reorganize settings nav and routes' })]
		}),
		flowStore: scaleRecoveryFlowStore
	}}
	loaders={[
		async () => {
			scaleRecoveryRecovered.current = false;
			scaleRecoveryFlowStore.deactivate();
			stubSession(DEFAULT_REQUESTS, buildSummary({ request_count: DEFAULT_REQUESTS.length }));
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL(`http://localhost/sessions/${STORY_SESSION_ID}?view=flow`),
					params: { sessionId: STORY_SESSION_ID }
				}
			}
		}
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		// The whole page draws before the flow does, which takes over a second on a slow machine.
		await waitFor(() => expect(canvas.getByText('Session flow')).toBeInTheDocument(), SLOW_PAGE);

		await waitFor(
			() =>
				expect(canvas.getAllByRole('button', { name: /^Inspect Worker \d+/ })).toHaveLength(
					SCALE_WORKER_COUNT
				),
			SLOW_PAGE
		);
		await expect(canvas.queryByRole('alert')).not.toBeInTheDocument();

		const stream = new ProxyEventStream();
		const adapter = createSessionFlowLiveAdapter({
			flowStore: scaleRecoveryFlowStore,
			resolveRequestSessionId: () => STORY_SESSION_ID
		});
		stream.state = 'connected';
		adapter.observeConnectionState(stream.state);
		stream.state = 'reconnecting';
		adapter.observeConnectionState(stream.state);
		await expect(canvas.getByText('Loading flow data…')).not.toBeVisible();

		let answer = (): void => {};
		recoveredAnswer = new Promise((resolve) => (answer = resolve));
		scaleRecoveryRecovered.current = true;
		stream.state = 'connected';
		adapter.observeConnectionState(stream.state);

		await waitFor(() => expect(canvas.getByText('Loading flow data…')).toBeVisible(), SLOW_PAGE);
		answer();
		await waitFor(
			() =>
				expect(canvas.getAllByRole('button', { name: /^Inspect Worker \d+/ })).toHaveLength(
					SCALE_WORKER_COUNT + 1
				),
			SLOW_PAGE
		);
		await waitFor(
			() => expect(canvas.getByText('Loading flow data…')).not.toBeVisible(),
			SLOW_PAGE
		);
		await expect(canvas.queryByText(/partly loaded/i)).not.toBeInTheDocument();
		await expect(canvas.queryByRole('alert')).not.toBeInTheDocument();

		adapter.dispose();
		stream.disconnect();
	}}
/>
