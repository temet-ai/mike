// @vitest-environment jsdom
import {
	cleanup,
	configure,
	fireEvent,
	render,
	screen,
	waitFor,
	within
} from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PointsReport } from '$lib/api/decisions';
import {
	__expireApiCacheFreshnessForTests,
	__resetApiCacheForTests
} from '$lib/stores/cache/apiCache.svelte';
import { decisionsAnswer, type Answer } from '$lib/decisions/__fixtures__/api';
import { NOW, pointsFixture, without } from '$lib/decisions/__fixtures__/points';
import { openAt, page } from '$lib/test-support/navigation.svelte';

vi.mock('$app/state', async () => await import('$lib/test-support/navigation.svelte'));
vi.mock('$app/navigation', async () => await import('$lib/test-support/navigation.svelte'));

import Page from './+page.svelte';

// Answers come from the fixtures at once; a busy machine may still be slow to draw them.
configure({ asyncUtilTimeout: 15_000 });

let answer: (path: string) => Answer | null;

const rowIds = () =>
	[...document.querySelectorAll('tbody[data-point]')].map((row) => row.getAttribute('data-point'));
const row = (point: string) =>
	document.querySelector<HTMLElement>(`tbody[data-point="${point}"]`) as HTMLElement;
/** The words of a cell, with a space where one line ends and the next begins. */
const cell = (point: string, at: number) =>
	row(point)
		.querySelectorAll('td')
		[at]?.innerHTML.replace(/<[^>]*>/g, ' ')
		.replace(/\s+/g, ' ')
		.trim();
const search = () => page.url.search;

async function open(path = '/decisions'): Promise<void> {
	openAt(path);
	render(Page);
	await waitFor(() => expect(document.querySelector('[aria-busy="true"]')).toBeNull());
}

beforeEach(() => {
	__resetApiCacheForTests();
	answer = decisionsAnswer;
	vi.useFakeTimers({ toFake: ['Date'], now: NOW });
	vi.stubGlobal(
		'fetch',
		vi.fn(async (input: RequestInfo | URL) => {
			const { status = 200, body } = answer(String(input)) ?? { status: 404, body: {} };
			return new Response(JSON.stringify(body), { status });
		})
	);
});

afterEach(async () => {
	cleanup();
	vi.useRealTimers();
	vi.unstubAllGlobals();
	const { invalidateApiCache } = await import('$lib/stores/cache/apiCache.svelte');
	await invalidateApiCache('');
});

describe('Now', () => {
	it('lists every point under its area and no retired name', async () => {
		await open();
		expect(rowIds()).toHaveLength(41);
		expect(screen.getAllByRole('rowheader').map((h) => h.textContent)).toHaveLength(6);
		expect(document.body.textContent).not.toContain('verifier_precheck');
		expect(document.body.textContent).toContain('Last answered by qwen3-4b-decisions-2 unless');
	});

	it('keeps proof, clues and agreement in their own columns', async () => {
		await open();
		expect(cell('mail_reply_link', 5)).toBe('No proven cases yet 0 cases');
		expect(cell('mail_reply_link', 6)).toBe('90 for 3 against');
		expect(cell('change_author', 7)).toBe('Claude 58 of 94');
		expect(cell('turn_judge', 5)).toContain('124 of 142 proven right');
		expect(screen.getByRole('table', { name: 'Decision points' }).textContent).not.toMatch(
			/(^|[^\d])0%/
		);
	});

	it('says why a figure is missing', async () => {
		await open();
		expect(cell('gate_blame', 1)).toBe('0 never asked');
		expect(cell('weasel_after', 1)).toBe('0 last 15 Nov');
		expect(cell('weasel_after', 2)).toBe('none');
		expect(cell('lesson_shape', 1)).toBe('0 310 by rule');
		expect(cell('turn_judge', 1)).toBe('84 of 1,602 61 skipped');
		expect(cell('supply_verdict', 1)).toBe('15,435 of 16,020 585 skipped');
		expect(cell('supply_verdict', 2)).toBe('14,542 881 not sent 12 timed out');
		expect(cell('skill_trigger', 0)).toContain('off');
	});

	it('names the learned model that gave the last answer of a point', async () => {
		await open();
		expect(cell('session_judge', 0)).toContain('v2, learned model');
	});

	it('opens a training to the scores of its questions', async () => {
		await open();
		const table = screen.getByRole('table', { name: 'Trainings' });
		const [first] = within(table).getAllByRole('button', { expanded: false });
		await fireEvent.click(first as HTMLElement);
		const scores = screen.getByRole('table', { name: /^Scores of the training of/ });
		expect(within(scores).getAllByRole('rowheader')[0]?.textContent).toBe('Got worse2 scores');
		expect(
			within(scores).getAllByRole('link', { name: 'Turn judge' })[0]?.getAttribute('href')
		).toBe('/decisions/turn_judge?tab=learning');
	});

	it('says that there are no trainings yet, also on a mike without the route', async () => {
		answer = (path) =>
			path.includes('/model-runs') ? { status: 404, body: {} } : decisionsAnswer(path);
		await open();
		expect(document.body.textContent).toContain('No trainings yet. The first one will show here.');
		expect(screen.queryByRole('table', { name: 'Trainings' })).toBeNull();
	});

	it('sorts on a head three ways and keeps the choice in the URL', async () => {
		await open();
		const areas = rowIds();
		const time = () => screen.getByRole('button', { name: 'Time' });
		await fireEvent.click(time());
		expect(rowIds()[0]).toBe('supply_verdict');
		expect(search()).toBe('?sort=time');
		expect(screen.queryAllByRole('rowheader')).toHaveLength(0);
		await fireEvent.click(time());
		expect(rowIds()[0]).not.toBe('supply_verdict');
		await fireEvent.click(time());
		expect(rowIds()).toEqual(areas);
		expect(search()).toBe('');
	});

	it('repaints a refresh in place, sorted or filtered, without moving a row', async () => {
		await open('/decisions?sort=asked&state=unresolved');
		const before = rowIds();
		const report = pointsFixture();
		answer = (path) =>
			path.includes('/points')
				? {
						body: {
							...report,
							points: report.points.map((p, i) => ({
								...p,
								state: 'rule',
								volume: { ...p.volume, asked: i }
							}))
						}
					}
				: decisionsAnswer(path);
		__expireApiCacheFreshnessForTests();
		document.dispatchEvent(new Event('visibilitychange'));
		await waitFor(() =>
			expect(cell(before[0] as string, 1)).not.toBe('15,435 of 16,020 585 skipped')
		);
		expect(rowIds()).toEqual(before);
	});

	it('changes the window without moving a row', async () => {
		await open();
		const before = rowIds();
		const asked = cell('turn_judge', 1);
		await fireEvent.change(screen.getByRole('combobox', { name: 'Window' }), {
			target: { value: '28' }
		});
		await waitFor(() => expect(cell('turn_judge', 1)).not.toBe(asked));
		expect(rowIds()).toEqual(before);
		expect(search()).toBe('?days=28');
		expect(row('turn_judge').querySelector('a')?.getAttribute('href')).toBe(
			'/decisions/turn_judge?days=28'
		);
	});

	it('filters by text and state together, and clears both', async () => {
		await open('/decisions?state=inactive&q=fleet');
		expect(rowIds()).toEqual(['fleet_wake_check']);
		await fireEvent.input(screen.getByRole('searchbox'), { target: { value: 'nothing here' } });
		await screen.findByText('No points match');
		await fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
		expect(rowIds()).toHaveLength(41);
		expect(search()).toBe('');
	});

	it('names the state that holds no point', async () => {
		answer = (path) => {
			const found = decisionsAnswer(path);
			const report = found?.body as PointsReport;
			return { body: { ...report, points: report.points.filter((p) => p.state !== 'rule') } };
		};
		await open('/decisions?state=rule');
		expect(screen.getByText('No point is settled by a rule')).toBeTruthy();
	});
});

describe('when something is missing', () => {
	it.each([
		'label',
		'variants',
		'state',
		'why',
		'policy',
		'answered_by',
		'last_asked_at',
		'last_applied_at',
		'volume',
		'time',
		'labels',
		'effects',
		'learning',
		'area'
	] as const)('still lists every point without %s', async (field) => {
		const report = pointsFixture();
		answer = () => ({ body: { ...report, points: report.points.map((p) => without(p, field)) } });
		await open();
		expect(rowIds()).toHaveLength(41);
	});

	it('works with a mike older than the exceptions of a fleet', async () => {
		const report = pointsFixture();
		answer = () => ({
			body: {
				...report,
				points: report.points.map((p) => ({ ...p, policy: without(p.policy, 'exceptions') }))
			}
		});
		await open();
		expect(rowIds()).toHaveLength(41);
		expect(cell('fleet_triage', 0)).not.toContain('differs by fleet');
	});

	it('shows the layer switched off and keeps the figures', async () => {
		answer = () => ({ body: pointsFixture(7, false) });
		await open();
		const strip = screen.getByText('Decisions are off').closest('[role="status"]') as HTMLElement;
		expect(within(strip).getByRole('link').getAttribute('href')).toBe(
			'/settings/steering#decisions'
		);
		expect(rowIds()).toHaveLength(41);
	});

	it('tells an older mike from a failed read, and reads again', async () => {
		answer = () => ({ status: 404, body: {} });
		openAt('/decisions');
		render(Page);
		await screen.findByText('This mike has no decisions data');
		answer = () => ({ status: 503, body: { error: 'the database is away' } });
		await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
		await screen.findByText('Could not load the decision points');
		expect(screen.getByText('the database is away')).toBeTruthy();
		answer = decisionsAnswer;
		await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
		await waitFor(() => expect(rowIds()).toHaveLength(41));
		expect(screen.queryByRole('alert')).toBeNull();
	});
});

describe('the other views', () => {
	it('shows eight weeks held against Claude, and counts clues without a share', async () => {
		await open('/decisions?view=weeks');
		const table = await screen.findByRole('table', { name: 'Same answer as Claude, by week' });
		expect(within(table).getAllByRole('columnheader')).toHaveLength(9);
		expect(table.textContent).not.toMatch(/\bright\b/);
		await fireEvent.click(screen.getByRole('button', { name: 'Later events' }));
		const clues = screen.getByRole('table', { name: 'Clues for the answer, by week' });
		expect(clues.textContent).toContain('103 for, 9 against');
		expect(clues.textContent).not.toContain('%');
		expect(within(clues).getAllByRole('link')[0]?.getAttribute('href')).toBe(
			'/decisions/prod_detect?tab=overview#weeks'
		);
		const names = () =>
			[...document.querySelectorAll('tbody[data-point]')].map((r) => r.getAttribute('data-point'));
		const weeks = names();
		await fireEvent.click(screen.getByRole('tab', { name: 'Now' }));
		await waitFor(() =>
			expect(screen.getByRole('table', { name: 'Decision points' })).toBeTruthy()
		);
		expect(names()).toEqual(weeks);
	});

	it('lists the retired names and leaves the filter and the band away', async () => {
		await open('/decisions?view=retired');
		const table = await screen.findByRole('table', { name: 'Retired points' });
		await waitFor(() => expect(within(table).getAllByRole('row')).toHaveLength(13));
		expect(screen.queryByRole('searchbox')).toBeNull();
		expect(document.querySelector('[data-slot="overview-band"]')).toBeNull();
		expect(screen.queryByRole('link', { name: 'Export' })).toBeNull();
		expect(screen.queryByRole('link', { name: 'Blind checks' })).toBeNull();
		for (const path of ['/decisions', '/decisions?view=weeks']) {
			cleanup();
			await open(path);
			const check = screen.getByRole('link', { name: 'Blind checks' });
			expect(check.getAttribute('href')).toBe('/decisions/check');
			expect(check.nextElementSibling?.textContent?.trim()).toBe('Export');
		}
	});
});
