// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	__expireApiCacheFreshnessForTests,
	__resetApiCacheForTests
} from '$lib/stores/cache/apiCache.svelte';

vi.mock('$app/state', () => ({ page: { url: new URL('http://localhost/memory') } }));
vi.mock('$app/navigation', () => ({ goto: vi.fn().mockResolvedValue(undefined) }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));

import Page from './+page.svelte';
import { load, type MemoryPageData } from './+page';

const EMPTY_PAGE = { items: [], total_count: 0, limit: 50, offset: 0 };

/** What a machine two hours ahead of UTC answers when its nightly hour is 3. */
let nextNightlyAt = '';
let runsAnswered: Promise<void> = Promise.resolve();
const ANSWERS: Record<string, unknown> = {
	'/api/memory/decisions': EMPTY_PAGE,
	'/api/memory/relations': EMPTY_PAGE,
	'/api/memory/lesson-outcomes': [],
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
