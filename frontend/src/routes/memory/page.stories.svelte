<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { userEvent, within, expect, waitFor } from 'storybook/test';
	import { clockFrom } from '$lib/test-support/storyClock';
	import Page from './+page.svelte';
	import {
		HARBOUR,
		HARBOUR_ON_LAPTOP,
		KEYED_PROJECTS,
		PROJECT_KEY_RE,
		stubKeyedProjects,
		withKeys
	} from '$lib/test-support/keyedProjects';
	import type { MemoryPageData } from './+page';
	import type { ConsolidationAction, ConsolidationRun } from '$lib/api/memoryDecisions';
	import type { LessonDto } from '$lib/types';
	import type { TopicMerge } from '$lib/api/lessonFiling';
	import type { LessonOutcomeSummary, LessonRelation } from '$lib/api/memoryFeedback';
	import type { FleetProjectSummary } from '$lib/fleet/types';
	import { DECISIONS_PER_PAGE, RELATIONS_PER_PAGE } from '$lib/components/memory/listPages';

	const KEY_OF_FOLDER = {
		'/Users/dev/temet-proxy': HARBOUR,
		'/Users/dev/other-repo': HARBOUR_ON_LAPTOP
	};

	const { Story } = defineMeta({
		title: 'Routes/Memory',
		component: Page,
		tags: ['autodocs'],
		beforeEach: clockFrom('2026-07-29T14:00:00Z')
	});

	const NEXT_NIGHTLY_AT = '2026-07-30T03:00:00+02:00';

	const RUNS: ConsolidationRun[] = [
		{
			id: 3,
			uuid: '018f7000-0000-7000-8000-000000000003',
			kind: 'session',
			trigger: 'schedule',
			status: 'completed',
			started_at: '2026-07-29T13:40:00Z',
			finished_at: '2026-07-29T13:40:04Z',
			error: null,
			action_count: 2
		},
		{
			id: 2,
			uuid: '018f7000-0000-7000-8000-000000000002',
			kind: 'upkeep',
			trigger: 'schedule',
			status: 'completed',
			started_at: '2026-07-29T03:00:00Z',
			finished_at: '2026-07-29T03:00:41Z',
			error: null,
			action_count: 5
		},
		{
			id: 1,
			uuid: '018f7000-0000-7000-8000-000000000001',
			kind: 'gc',
			trigger: 'schedule',
			status: 'completed',
			started_at: '2026-07-27T03:05:00Z',
			finished_at: '2026-07-27T03:05:12Z',
			error: null,
			action_count: 1
		}
	];

	const renderedText = (text: string) => {
		const shown = text.replaceAll('`', '');
		return (_: string, el: Element | null) =>
			el?.textContent === shown &&
			![...(el?.children ?? [])].some((child) => child.textContent === shown);
	};

	const ARCHIVED_ACTION: ConsolidationAction = {
		id: 68,
		run_id: 12,
		run_kind: 'session',
		lesson_id: 68,
		lesson_uuid: '018f7b2a-0000-7000-8000-000000000068',
		project_id: 3,
		project_path: '/Users/dev/temet-proxy',
		session_id: 501,
		session_uuid: '00000000-0000-4000-8000-000000000001',
		source_turn_id: 812,
		files_touched: ['crates/mike/src/store/persistence/lessons.rs'],
		agent_id: 4,
		lesson_text:
			'FIXED 2026-07-19: the seeded DB credential was postgres:postgres — corrected and confirmed the migration runner connects.',
		action_kind: 'archived_duplicate',
		outcome: 'applied',
		error: null,
		before_stage: 'daily',
		after_stage: 'archived',
		decided_by: 'embedding_distance',
		distance: 0.0421,
		threshold: 0.85,
		embedding_model: 'text-embedding-3-small',
		counterpart_lesson_id: 66,
		counterpart_uuid: '018f7b2a-0000-7000-8000-000000000066',
		counterpart_text: 'DB credential appears broken in local dev — needs investigation.',
		runners_up: [{ lesson_id: 61, distance: 0.79 }],
		rank_detail: null,
		injection_count: 4,
		created_at: '2026-07-19T09:13:00Z'
	};

	const PROMOTED_ACTION: ConsolidationAction = {
		id: 70,
		run_id: 12,
		run_kind: 'session',
		lesson_id: 70,
		lesson_uuid: '018f7b2a-0000-7000-8000-000000000070',
		project_id: 3,
		project_path: '/Users/dev/temet-proxy',
		session_id: 502,
		session_uuid: '00000000-0000-4000-8000-000000000002',
		source_turn_id: 820,
		files_touched: null,
		agent_id: null,
		lesson_text:
			'Prefer `scripts/cx` over the manual `.env` source preamble for cargo invocations.',
		action_kind: 'promoted_to_daily',
		outcome: 'applied',
		error: null,
		before_stage: 'raw',
		after_stage: 'daily',
		decided_by: null,
		distance: null,
		threshold: null,
		embedding_model: null,
		counterpart_lesson_id: null,
		counterpart_uuid: null,
		counterpart_text: null,
		runners_up: [],
		rank_detail: null,
		injection_count: 0,
		created_at: '2026-07-28T02:00:00Z'
	};

	const SKIPPED_ACTION: ConsolidationAction = {
		id: 71,
		run_id: 11,
		run_kind: 'nightly',
		lesson_id: 55,
		lesson_uuid: '018f7b2a-0000-7000-8000-000000000055',
		project_id: 3,
		project_path: '/Users/dev/temet-proxy',
		session_id: null,
		session_uuid: null,
		source_turn_id: null,
		files_touched: null,
		agent_id: null,
		lesson_text:
			'A recurrence on a different worker with inverted direction — guards were necessary but incomplete.',
		action_kind: 'evaluated',
		outcome: 'skipped',
		error: 'embedding service unavailable — neighbour search skipped',
		before_stage: 'daily',
		after_stage: 'daily',
		decided_by: null,
		distance: null,
		threshold: null,
		embedding_model: null,
		counterpart_lesson_id: null,
		counterpart_uuid: null,
		counterpart_text: null,
		runners_up: [],
		rank_detail: { consolidation_count: 2 },
		injection_count: null,
		created_at: '2026-07-25T03:00:00Z'
	};

	const PROJECTS_ALL: FleetProjectSummary[] = [
		{
			project_path: '/Users/dev/temet-proxy',
			session_count: 41,
			request_count: 612,
			first_seen: '2026-05-02T09:00:00Z',
			last_seen: '2026-07-29T13:40:04Z',
			pinned: true,
			custom_name: null
		},
		{
			project_path: '/Users/dev/other-repo',
			session_count: 6,
			request_count: 58,
			first_seen: '2026-06-11T10:00:00Z',
			last_seen: '2026-07-20T08:00:00Z',
			pinned: false,
			custom_name: null
		}
	];

	// Three pages, with the skipped one last.
	const DECISIONS_ALL: ConsolidationAction[] = [
		ARCHIVED_ACTION,
		PROMOTED_ACTION,
		...Array.from({ length: 2 * DECISIONS_PER_PAGE }, (_, i) => ({
			...SKIPPED_ACTION,
			id: 100 + i,
			outcome: 'applied' as const,
			error: null,
			lesson_text: `Checked again by the nightly run, decision ${i + 1}.`
		})),
		SKIPPED_ACTION
	];

	const RELATION_FROM_71_TEXT =
		'FIXED 2026-07-24: sccache + lld are required for the shared CARGO_TARGET_DIR — preflight-toolchain.sh now auto-installs both via Homebrew.';
	const RELATION_TO_42_TEXT =
		'The macOS linker needs lld installed manually before a shared target dir build will link in reasonable time.';

	const NAMED_RELATIONS: LessonRelation[] = [
		{
			id: 9,
			uuid: '018f7c00-0000-7000-8000-000000000009',
			kind: 'supersedes',
			status: 'proposed',
			method: 'adjudicated',
			from_lesson_id: 71,
			from_lesson_text: RELATION_FROM_71_TEXT,
			from_lesson_created_at: '2026-07-24T11:00:00Z',
			to_lesson_id: 42,
			to_lesson_text: RELATION_TO_42_TEXT,
			to_lesson_created_at: '2026-06-17T08:00:00Z',
			candidate_distance: 0.0421,
			evidence_json: { quoted_span: 'preflight-toolchain.sh now auto-installs both via Homebrew' },
			proposer_model: 'claude-sonnet-5',
			proposer_rationale:
				"Lesson #71 restates #42's linker requirement but adds the auto-install fix, making #42 obsolete guidance.",
			adjudicator_model: 'claude-opus-5',
			adjudicator_agrees: true,
			adjudicator_rationale:
				'Confirmed #71 is a strict superset of #42 — the manual-install step is now wrong.',
			detector_version: 'lesson-relations-v1',
			proposed_at: '2026-07-29T02:10:00Z',
			decided_at: null,
			decided_by: null,
			created_at: '2026-07-29T02:10:00Z'
		},
		{
			id: 5,
			uuid: '018f7c00-0000-7000-8000-000000000005',
			kind: 'contradicts',
			status: 'contested',
			method: 'adjudicated',
			from_lesson_id: 30,
			from_lesson_text:
				'Never start colima to pass a gate — the capture DB is remote and reachable without it.',
			from_lesson_created_at: '2026-07-20T10:00:00Z',
			to_lesson_id: 12,
			to_lesson_text:
				'Start colima before running the DB-backed test tier, or the connection will refuse.',
			to_lesson_created_at: '2026-05-02T09:00:00Z',
			candidate_distance: 0.091,
			evidence_json: {},
			proposer_model: 'claude-sonnet-5',
			proposer_rationale:
				'Both lessons address the same colima-startup step but reach opposite conclusions.',
			adjudicator_model: 'claude-opus-5',
			adjudicator_agrees: false,
			adjudicator_rationale:
				'These are not the same claim — #12 predates the remote-DB migration and was correct for a local-only setup at the time.',
			detector_version: 'lesson-relations-v1',
			proposed_at: '2026-07-28T09:00:00Z',
			decided_at: null,
			decided_by: null,
			created_at: '2026-07-28T09:00:00Z'
		}
	];

	// Three pages, the last with one relation.
	const RELATIONS_ALL: LessonRelation[] = [
		...NAMED_RELATIONS,
		...Array.from({ length: 2 * RELATIONS_PER_PAGE - 1 }, (_, i) => ({
			...NAMED_RELATIONS[0]!,
			id: 100 + i,
			uuid: `018f7c00-0000-7000-8000-${String(100 + i).padStart(12, '0')}`,
			status: 'rejected' as const,
			from_lesson_id: 300 + i,
			from_lesson_text: `Keep one build folder, relation ${i + 1}.`,
			to_lesson_id: 400 + i,
			to_lesson_text: `Give every checkout its own build folder, relation ${i + 1}.`,
			evidence_json: {},
			proposer_rationale: null,
			adjudicator_rationale: null
		}))
	];

	const OUTCOMES_ALL: LessonOutcomeSummary[] = [
		{
			lesson_id: 71,
			lesson_text: RELATION_FROM_71_TEXT,
			injection_count: 14,
			distinct_session_count: 9,
			outcome_counts: { success: 6, partial: 2, failure: 1, unknown: 0 },
			mean_quality_score: 0.6733
		},
		{
			lesson_id: 42,
			lesson_text: RELATION_TO_42_TEXT,
			injection_count: 3,
			distinct_session_count: 3,
			outcome_counts: { success: 0, partial: 0, failure: 0, unknown: 0 },
			mean_quality_score: null
		}
	];

	const TOPIC_MERGES: TopicMerge[] = [
		{
			id: 3,
			project_id: 3,
			from_topic: 'tide-table',
			to_topic: 'tide-tables',
			status: 'suggested',
			found_by: 'shared_words',
			probability: 0.82,
			lessons: 0,
			decided_by: 'mike',
			created_at: '2026-07-28T09:00:00Z',
			decided_at: '2026-07-28T09:00:00Z',
			project_path: '/Users/dev/temet-proxy',
			from_lessons: 2,
			to_lessons: 5
		}
	];

	function buildData(): MemoryPageData {
		return {
			runs: RUNS,
			runsLoadError: null,
			decisions: {
				items: DECISIONS_ALL.filter((_, i) => i < DECISIONS_PER_PAGE),
				total_count: DECISIONS_ALL.length,
				limit: DECISIONS_PER_PAGE,
				offset: 0
			},
			decisionsLoadError: null,
			relations: {
				items: RELATIONS_ALL.filter((_, i) => i < RELATIONS_PER_PAGE),
				total_count: RELATIONS_ALL.length,
				limit: RELATIONS_PER_PAGE,
				offset: 0
			},
			relationsLoadError: null,
			topicMerges: TOPIC_MERGES,
			topicMergesLoadError: null,
			lessonOutcomes: OUTCOMES_ALL,
			lessonOutcomesLoadError: null,
			projects: PROJECTS_ALL,
			projectsLoadError: null,
			nextNightlyAt: NEXT_NIGHTLY_AT
		};
	}

	const SECTIONS = [
		'Topics that may be the same',
		`Relationships · ${RELATIONS_ALL.length}`,
		`Outcomes · ${OUTCOMES_ALL.length}`,
		'Possible new failure patterns',
		'Proposed standing directives',
		`Decisions · ${DECISIONS_ALL.length}`
	];

	/** The distance from the top at which a word of the text is drawn. */
	function lineOf(text: Element, word: string): number {
		const words = document.createTreeWalker(text, NodeFilter.SHOW_TEXT);
		while (words.nextNode()) {
			const node = words.currentNode;
			const at = node.textContent?.indexOf(word) ?? -1;
			if (at < 0) continue;
			const range = document.createRange();
			range.setStart(node, at);
			range.setEnd(node, at + word.length);
			return Math.round(range.getBoundingClientRect().top);
		}
		throw new Error(`the text has no "${word}"`);
	}

	function jsonResponse(body: unknown): Promise<Response> {
		return Promise.resolve(
			new Response(JSON.stringify(body), {
				status: 200,
				headers: { 'content-type': 'application/json' }
			})
		);
	}

	/** While set, an answer about decisions waits for it. */
	let decisionsAnswer: Promise<void> | null = null;

	/** Holds the next answers about decisions back until the function it returns is called. */
	function holdDecisions(): () => void {
		let release = (): void => {};
		decisionsAnswer = new Promise((resolve) => (release = resolve));
		return () => {
			decisionsAnswer = null;
			release();
		};
	}

	function stubMemoryFetch(): void {
		decisionsAnswer = null;
		globalThis.fetch = (async (input: RequestInfo | URL) => {
			const url =
				typeof input === 'string'
					? input
					: input instanceof URL
						? input.href
						: (input as Request).url;

			if (url.includes('/api/memory/decisions')) {
				await decisionsAnswer;
				const search = new URL(url, 'http://localhost').searchParams;
				const offset = Number(search.get('offset') ?? '0');
				const limit = Number(search.get('limit') ?? '50');
				const actionKind = search.get('action_kind');
				const project = search.get('project');
				let filtered = DECISIONS_ALL;
				if (actionKind) filtered = filtered.filter((a) => a.action_kind === actionKind);
				if (project) filtered = filtered.filter((a) => a.project_path === project);
				return jsonResponse({
					items: filtered.slice(offset, offset + limit),
					total_count: filtered.length,
					limit,
					offset
				});
			}
			if (url.includes('/api/memory/consolidation/runs')) {
				const search = new URL(url, 'http://localhost').searchParams;
				const kind = search.get('kind');
				const offset = Number(search.get('offset') ?? '0');
				const limit = Number(search.get('limit') ?? '50');
				const filtered = kind ? RUNS.filter((r) => r.kind === kind) : RUNS;
				return jsonResponse({
					items: filtered.slice(offset, offset + limit),
					total_count: filtered.length,
					limit,
					offset,
					next_nightly_at: NEXT_NIGHTLY_AT
				});
			}
			if (url.includes('/api/memory/relations/')) {
				const match = url.match(/\/api\/memory\/relations\/(\d+)\/(confirm|reject)/);
				const id = match ? Number(match[1]) : null;
				const action = match ? match[2] : null;
				const relation = RELATIONS_ALL.find((r) => r.id === id);
				if (relation && action) {
					return jsonResponse({
						...relation,
						status: action === 'confirm' ? 'confirmed' : 'rejected',
						decided_at: '2026-07-29T14:00:00Z'
					});
				}
				return jsonResponse({ error: 'relation not found' });
			}
			if (url.includes('/api/memory/relations')) {
				const search = new URL(url, 'http://localhost').searchParams;
				const offset = Number(search.get('offset') ?? '0');
				const limit = Number(search.get('limit') ?? '50');
				return jsonResponse({
					items: RELATIONS_ALL.slice(offset, offset + limit),
					total_count: RELATIONS_ALL.length,
					limit,
					offset
				});
			}
			if (url.includes('/api/semantic/patterns/candidates')) {
				return jsonResponse({ candidates: [], total: 0, limit: 10, offset: 0 });
			}
			if (url.includes('/api/directive-proposals')) {
				return jsonResponse({ proposals: [], next_cursor: null });
			}
			if (url.includes('/api/memory/lesson-outcomes')) {
				return jsonResponse(OUTCOMES_ALL);
			}
			if (url.includes('/api/projects')) {
				return jsonResponse(PROJECTS_ALL);
			}
			if (url.includes('/restore')) {
				const restored: LessonDto = {
					id: 68,
					project_id: 3,
					project_path: '/Users/dev/temet-proxy',
					kind: 'long_term',
					text: ARCHIVED_ACTION.lesson_text,
					source_turn_id: 812,
					created_at: '2026-07-19T09:13:00Z',
					expires_at: null,
					topic: null
				};
				return jsonResponse(restored);
			}
			return jsonResponse({});
		}) as typeof fetch;
	}
</script>

<Story
	name="Default"
	loaders={[
		async () => {
			stubMemoryFetch();
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: { page: { url: new URL('http://localhost/memory'), params: {} } }
		}
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);

		await expect(canvas.getByText(/your files are not altered/i)).toBeInTheDocument();

		const intro = canvasElement.querySelector('[data-slot="page-intro-lede"]')!;
		await expect(intro.textContent?.replace(/\s+/g, ' ').trim()).toBe(
			"What consolidation has done to your project's lessons — every promotion, archive, and restore, with the evidence behind it. Answers you give here are carried out and kept as feedback."
		);
		await expect(within(intro as HTMLElement).getByRole('button')).toHaveAccessibleName(
			/what is lesson/i
		);
		await expect(lineOf(intro, 'every')).toBe(lineOf(intro, 'lessons'));

		await expect(
			canvas.getByRole('button', { name: /^tide-table and tide-tables/ })
		).toHaveAttribute('aria-expanded', 'false');
		const headings = canvas.getAllByRole('heading', { level: 2 });
		await expect(headings.map((h) => h.textContent?.trim())).toEqual(SECTIONS);
		const headingStyles = headings.map((h) => {
			const { fontFamily, fontWeight, textTransform, fontSize, color } = getComputedStyle(h);
			return [fontFamily, fontWeight, textTransform, fontSize, color].join(' | ');
		});
		await expect([...new Set(headingStyles)]).toHaveLength(1);
		await expect(await canvas.findByText('Last nightly upkeep')).toBeInTheDocument();
		await expect(
			await canvas.findByText(renderedText(ARCHIVED_ACTION.lesson_text))
		).toBeInTheDocument();
		await expect(canvasElement.querySelectorAll('[data-action-id]')).toHaveLength(
			DECISIONS_PER_PAGE
		);

		await expect(
			await canvas.findByRole('heading', { name: 'Lesson 71 replaces lesson 42' })
		).toBeInTheDocument();
		await expect(canvas.getByText('Lesson 42 · 17 Jun')).toBeInTheDocument();
		await expect(
			canvas.getAllByText(RELATIONS_ALL[0]!.from_lesson_text).length
		).toBeGreaterThanOrEqual(2);
		await expect(canvas.getByText(RELATIONS_ALL[1]!.to_lesson_text)).toBeInTheDocument();
		await expect(canvas.getByText('contested')).toBeInTheDocument();
		await expect(canvas.getByText(RELATIONS_ALL[0]!.proposer_rationale!)).toBeInTheDocument();

		const confirmButtons = canvas.getAllByRole('button', { name: /^confirm$/i });
		await userEvent.click(confirmButtons[0]!);
		await waitFor(() => expect(canvas.getByText('confirmed')).toBeInTheDocument());
		await expect(canvas.getAllByRole('button', { name: /^confirm$/i }).length).toBe(
			confirmButtons.length - 1
		);
		await expect(
			canvas.getByText('Confirmed. Sessions no longer get lesson 42.', { selector: 'article p' })
		).toBeInTheDocument();
		await userEvent.click(canvas.getByRole('button', { name: 'says the same again' }));
		await expect(
			await canvas.findByText(/^Rejected, because lesson 30 says the same as lesson 12\./, {
				selector: 'article p'
			})
		).toBeInTheDocument();

		const relationIds = () =>
			[...canvasElement.querySelectorAll('[data-relation-id]')].map((card) =>
				Number(card.getAttribute('data-relation-id'))
			);
		const relationsSeen = relationIds();
		await expect(relationsSeen).toHaveLength(RELATIONS_PER_PAGE);
		const nextRelations = canvas.getByRole('button', { name: 'Next page of Relationships' });
		while (nextRelations.getAttribute('aria-disabled') !== 'true') {
			const last = relationIds().at(-1);
			await userEvent.click(nextRelations);
			await waitFor(() => expect(relationIds().at(-1)).not.toBe(last));
			relationsSeen.push(...relationIds());
		}
		await expect(relationsSeen).toEqual(RELATIONS_ALL.map((relation) => relation.id));

		await expect(canvas.getByText(/not proof the lesson caused it/i)).toBeInTheDocument();
		await expect(canvas.getByText('success 6')).toBeInTheDocument();
		await expect(canvas.getByText('average quality 0.67')).toBeInTheDocument();

		const decisionsPage = canvas.getByRole('textbox', { name: /^page of decisions/i });
		await userEvent.clear(decisionsPage);
		await userEvent.type(decisionsPage, '3');
		await userEvent.tab();
		await waitFor(() => expect(canvas.getByText(SKIPPED_ACTION.error!)).toBeInTheDocument());
		await expect(canvas.getByRole('button', { name: 'Next page of Decisions' })).toHaveAttribute(
			'aria-disabled',
			'true'
		);
		const previousDecisions = canvas.getByRole('button', { name: 'Previous page of Decisions' });
		await userEvent.click(previousDecisions);
		await waitFor(() => expect(decisionsPage).toHaveValue('2'));
		await userEvent.click(previousDecisions);

		const restoreButton = await canvas.findByRole('button', { name: /restore this lesson/i });
		await userEvent.click(restoreButton);
		await waitFor(() =>
			expect(canvas.queryByRole('button', { name: /restore this lesson/i })).not.toBeInTheDocument()
		);

		const actionSelect = canvas.getByLabelText('Action') as HTMLSelectElement;
		await userEvent.selectOptions(actionSelect, 'promoted_to_daily');
		await userEvent.click(canvas.getByRole('button', { name: /^apply$/i }));
		await waitFor(() =>
			expect(canvas.getByRole('heading', { name: /^decisions/i })).toHaveTextContent(
				'Decisions · 1'
			)
		);
		await expect(canvas.queryByRole('navigation', { name: 'Decisions pages' })).toBeNull();
		await expect(canvas.getByText(renderedText(PROMOTED_ACTION.lesson_text))).toBeInTheDocument();

		const projectSelect = canvas.getByLabelText('Project') as HTMLSelectElement;
		await expect(
			within(projectSelect).getByRole('option', { name: 'other-repo' })
		).toBeInTheDocument();

		await userEvent.selectOptions(projectSelect, '/Users/dev/other-repo');
		await userEvent.click(canvas.getByRole('button', { name: /^apply$/i }));
		await waitFor(() =>
			expect(canvas.getByText(/No decisions match project other-repo/i)).toBeInTheDocument()
		);
		await expect(canvas.getByText(/require an exact match/i)).toBeInTheDocument();

		const knownProjectButton = canvas.getByRole('button', { name: 'temet-proxy' });
		await userEvent.click(knownProjectButton);
		await waitFor(() =>
			expect(canvas.getByText(renderedText(PROMOTED_ACTION.lesson_text))).toBeInTheDocument()
		);

		await userEvent.selectOptions(projectSelect, '__other__');
		const otherProjectInput = canvas.getByPlaceholderText(
			'/exact/project/path'
		) as HTMLInputElement;
		await expect(otherProjectInput).toHaveValue('');

		await userEvent.type(otherProjectInput, '/mnt/data/projects/temet/temet-proxy');
		await userEvent.click(canvas.getByRole('button', { name: /^apply$/i }));
		await waitFor(() =>
			expect(
				canvas.getByText(
					/No decisions match project temet-proxy \(\/mnt\/data\/projects\/temet\/temet-proxy\)/i
				)
			).toBeInTheDocument()
		);
	}}
>
	{#snippet template()}
		<div class="h-[900px] w-[1100px] overflow-y-auto bg-[var(--surface-bg)]">
			<Page data={buildData()} />
		</div>
	{/snippet}
</Story>

<Story
	name="The filter form stays in place"
	loaders={[
		async () => {
			stubMemoryFetch();
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: { page: { url: new URL('http://localhost/memory'), params: {} } }
		}
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const window = canvas.getByTestId('window');
		const apply = canvas.getByRole('button', { name: /^apply$/i });
		const form = apply.closest('form')!;
		const top = () => Math.round(form.getBoundingClientRect().top);
		const shown = () => canvasElement.querySelectorAll('[data-action-id]').length;

		window.scrollTop += top() - window.getBoundingClientRect().top - 80;
		await expect(shown()).toBe(DECISIONS_PER_PAGE);
		await userEvent.selectOptions(canvas.getByLabelText('Action'), 'promoted_to_daily');
		let before = top();
		let answer = holdDecisions();
		await userEvent.click(apply);
		await expect(await canvas.findByText('Loading…')).toBeVisible();
		await expect(top()).toBe(before);
		await expect(shown()).toBe(DECISIONS_PER_PAGE);
		answer();
		await waitFor(() => expect(shown()).toBe(1));
		await expect(canvas.queryByText('Loading…')).toBeNull();
		await expect(top()).toBe(before);

		window.scrollTop = window.scrollHeight;
		before = top();
		answer = holdDecisions();
		await userEvent.click(canvas.getByRole('button', { name: /^clear$/i }));
		await expect(await canvas.findByText('Loading…')).toBeVisible();
		await expect(top()).toBe(before);
		await expect(shown()).toBe(1);
		answer();
		await waitFor(() => expect(shown()).toBe(DECISIONS_PER_PAGE));
		await expect(top()).toBe(before);
	}}
>
	{#snippet template()}
		<div data-testid="window" class="h-dvh overflow-y-auto bg-[var(--surface-bg)]">
			<Page data={buildData()} />
		</div>
	{/snippet}
</Story>

<Story
	name="Projects without a folder"
	loaders={[
		async () => {
			stubMemoryFetch();
			stubKeyedProjects(KEY_OF_FOLDER);
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: { page: { url: new URL('http://localhost/memory'), params: {} } }
		}
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const ofHarbour = await canvas.findAllByText('harbour (/srv/harbour on lighthouse)');
		await expect(ofHarbour.length).toBeGreaterThan(1);
		const options = within(canvas.getByLabelText('Project')).getAllByRole('option');
		await expect(options.map((option) => option.textContent?.trim())).toEqual(
			expect.arrayContaining([
				'harbour (/srv/harbour on lighthouse)',
				'harbour (/Users/sam/code/harbour on laptop)',
				'Tide tables',
				'This machine',
				'laptop'
			])
		);
		await expect(canvasElement.textContent).not.toMatch(PROJECT_KEY_RE);
	}}
>
	{#snippet template()}
		<div class="bg-[var(--surface-bg)]">
			<Page data={{ ...withKeys(buildData(), KEY_OF_FOLDER), projects: KEYED_PROJECTS }} />
		</div>
	{/snippet}
</Story>
