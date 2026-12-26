// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	__expireApiCacheFreshnessForTests,
	__resetApiCacheForTests
} from '$lib/stores/cache/apiCache.svelte';

vi.mock('$app/state', () => ({ page: { url: new URL('http://localhost/memory') } }));
vi.mock('$app/navigation', () => ({ goto: vi.fn().mockResolvedValue(undefined) }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));

import type { LessonRelation } from '$lib/api/memoryFeedback';
import { NoAnswerError } from '$lib/api/decisions';
import Page from './+page.svelte';
import { load, type MemoryPageData } from './+page';

const EMPTY_PAGE = { items: [], total_count: 0, limit: 50, offset: 0 };

/** What a machine two hours ahead of UTC answers when its nightly hour is 3. */
let nextNightlyAt = '';
let runsAnswered: Promise<void> = Promise.resolve();
const RELATION: LessonRelation = {
	id: 9,
	uuid: '018f7c00-0000-7000-8000-000000000009',
	kind: 'refines',
	status: 'proposed',
	method: 'write_time',
	from_lesson_id: 412,
	from_lesson_text: 'Water the tomatoes in the morning, before the sun is on them.',
	from_lesson_created_at: '2026-12-03T08:00:00Z',
	to_lesson_id: 398,
	to_lesson_text: 'Water the tomatoes in the morning.',
	to_lesson_created_at: '2026-11-12T08:00:00Z',
	candidate_distance: null,
	evidence_json: {},
	proposer_model: null,
	proposer_rationale: null,
	adjudicator_model: null,
	adjudicator_agrees: null,
	adjudicator_rationale: null,
	detector_version: 'lesson-relations-v1',
	proposed_at: '2026-12-14T08:00:00Z',
	decided_at: null,
	decided_by: null,
	created_at: '2026-12-14T08:00:00Z'
};

const ANSWERS: Record<string, unknown> = {
	'/api/memory/decisions': EMPTY_PAGE,
	'/api/memory/relations': EMPTY_PAGE,
	'/api/memory/lesson-outcomes': [],
	'/api/lessons/topic-merges': [],
	'/api/projects': [],
	'/api/settings': {
		settings: [{ key: 'lesson_worker.nightly_consolidation_hour', value: 3 }]
	}
};

async function answer(input: RequestInfo | URL): Promise<Response> {
	const { pathname } = new URL(String(input), 'http://localhost');
	if (pathname === '/api/memory/consolidation/runs') await runsAnswered;
	const body =
		pathname === '/api/memory/consolidation/runs'
			? { ...EMPTY_PAGE, next_nightly_at: nextNightlyAt }
			: ANSWERS[pathname];
	return new Response(JSON.stringify(body ?? { error: 'not stubbed' }), {
		status: body === undefined ? 404 : 200,
		headers: { 'content-type': 'application/json' }
	});
}

async function openPage(): Promise<void> {
	const data = (await load({} as Parameters<typeof load>[0])) as MemoryPageData;
	render(Page, { data });
}

async function nextNightlyCell(): Promise<HTMLElement | null> {
	return (await screen.findByText('Next nightly (expected)')).parentElement;
}

beforeEach(() => {
	__resetApiCacheForTests();
	nextNightlyAt = '2026-12-18T03:00:00+02:00';
	runsAnswered = Promise.resolve();
	vi.stubEnv('TZ', 'Africa/Johannesburg');
	vi.useFakeTimers({ toFake: ['Date'], now: new Date('2026-12-17T08:00:00Z') });
	vi.stubGlobal(
		'fetch',
		vi.fn(async (input: RequestInfo | URL) => answer(input))
	);
});

afterEach(() => {
	cleanup();
	vi.useRealTimers();
	vi.unstubAllEnvs();
	vi.unstubAllGlobals();
});

describe('memory page runs strip', () => {
	it('shows the next nightly run at the hour on the machine that runs it', async () => {
		expect(new Date('2026-12-17T08:00:00Z').getHours()).toBe(10);
		await openPage();

		expect((await nextNightlyCell())?.textContent).toContain('18 Dec, 03:00');
	});

	it.each(['before', 'after'])(
		'replaces the time stored the day before when the answer comes %s the page is drawn',
		async (when) => {
			await openPage();
			cleanup();

			vi.setSystemTime(new Date('2026-12-18T08:00:00Z'));
			__expireApiCacheFreshnessForTests();
			nextNightlyAt = '2026-12-19T03:00:00+02:00';
			let release = (): void => {};
			if (when === 'after') runsAnswered = new Promise((resolve) => (release = resolve));
			await openPage();
			release();

			await waitFor(async () =>
				expect((await nextNightlyCell())?.textContent).toContain('19 Dec, 03:00')
			);
		}
	);
});

describe('answering a relation', () => {
	const path = `/api/memory/relations/${RELATION.id}/reject`;
	let sent: unknown[] = [];

	/** Opens the page with two relations; `decide` answers the rejections, `now` is read after one. */
	async function openWithRelations(
		decide: () => Response | Promise<Response>,
		now: Partial<LessonRelation> = {}
	): Promise<void> {
		sent = [];
		const items = [RELATION, { ...RELATION, id: 10, from_lesson_id: 500 }];
		vi.stubGlobal(
			'fetch',
			vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
				const { pathname } = new URL(String(input), 'http://localhost');
				if (init?.method === 'POST') {
					sent.push(init.body === undefined ? null : JSON.parse(String(init.body)));
					return decide();
				}
				if (pathname === '/api/memory/relations') {
					const read = items.map((r, i) => (i === 0 && sent.length > 0 ? { ...r, ...now } : r));
					return Response.json({ ...EMPTY_PAGE, items: read, total_count: read.length });
				}
				return answer(input);
			})
		);
		await openPage();
	}

	const card = async () => screen.findByRole('article', { name: 'Lesson 412 adds to lesson 398' });

	it('sends the reason with the rejection, says what came of it and leaves the next one be', async () => {
		let release = (): void => {};
		const answered = new Promise<void>((resolve) => (release = resolve));
		await openWithRelations(async () => {
			await answered;
			return Response.json({
				...RELATION,
				status: 'rejected',
				decided_at: '2026-12-17T08:00:00Z'
			});
		});
		const first = within(await card());
		await fireEvent.click(first.getByRole('button', { name: 'says the same again' }));

		expect(sent).toEqual([{ right_kind: 'recurs' }]);
		expect(first.getByRole('button', { name: 'Reject' }).getAttribute('aria-disabled')).toBe(
			'true'
		);
		const next = within(screen.getByRole('article', { name: 'Lesson 500 adds to lesson 398' }));
		expect(next.getByRole('button', { name: 'Reject' }).getAttribute('aria-disabled')).toBe(
			'false'
		);

		release();
		const result =
			'Rejected, because lesson 412 says the same as lesson 398. No new relation is made.';
		await first.findByText(result);
		expect(screen.getAllByText(result, { selector: '[role="status"]' })).toHaveLength(1);
		expect(first.getByText('rejected')).toBeTruthy();
		await waitFor(async () => expect(document.activeElement).toBe(await card()));
	});

	it('shows a refusal as it came and keeps the reason marked', async () => {
		await openWithRelations(() =>
			Response.json({ error: 'relation 9 was already decided' }, { status: 409 })
		);
		const first = within(await card());
		await fireEvent.click(first.getByRole('button', { name: 'is unrelated' }));

		expect((await first.findByRole('alert')).textContent).toBe('relation 9 was already decided');
		const picked = first.getByRole('button', { name: /^is unrelated\s?, chosen$/ });
		expect(picked.getAttribute('aria-disabled')).toBe('false');
	});

	it.each([
		['the same way', 'rejected', 'Rejected.', /· answered just now$/],
		['the other way', 'confirmed', 'It had already been confirmed.', /· answered 5m ago$/]
	] as const)(
		'looks when the reply got lost, and shows a relation decided %s',
		async (_, status, result, foot) => {
			await openWithRelations(() => Promise.reject(new TypeError('Failed to fetch')), {
				status,
				decided_at: '2026-12-17T07:55:00Z',
				decided_by: 'operator'
			});
			const first = within(await card());
			await fireEvent.click(first.getByRole('button', { name: 'Reject' }));

			await first.findByText(result);
			expect(first.getByText(status)).toBeTruthy();
			expect(first.queryByRole('alert')).toBeNull();
			expect(first.queryByRole('button', { name: 'Reject' })).toBeNull();
			const line = first.getByText(/^Found when the lesson was written/);
			expect(line.textContent?.replace(/\s+/g, ' ').trim()).toMatch(foot);
			expect(screen.getAllByText(result, { selector: '[role="status"]' })).toHaveLength(1);
			await waitFor(async () => expect(document.activeElement).toBe(await card()));
		}
	);

	it('sends no body without a reason, and says when mike did not answer', async () => {
		await openWithRelations(() => Promise.reject(new TypeError('Failed to fetch')));
		const first = within(await card());
		await fireEvent.click(first.getByRole('button', { name: 'Reject' }));

		expect(sent).toEqual([null]);
		expect((await first.findByRole('alert')).textContent).toBe(
			new NoAnswerError('POST', path).message
		);
	});
});
