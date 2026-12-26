// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	ACTION_EFFECTS,
	DIRECTIVE_PROPOSALS,
	IMPROVEMENT_SUMMARY,
	LESSON_CANDIDATES,
	LESSON_DETAIL_RAW,
	TREND_RESPONSE
} from '$lib/test-support/improvementFixtures';
import { REPEATS } from '$lib/test-support/repeatedAsksFixtures';
import { WEEK_WITH_FINDS } from '$lib/test-support/finishChecksFixtures';

const api = vi.hoisted(() => ({
	listLessonCandidates: vi.fn(),
	getImprovementSummary: vi.fn(),
	listActionEffects: vi.fn(),
	getCorrectionTrend: vi.fn(),
	getRepeats: vi.fn(),
	getFinishChecks: vi.fn(),
	getLessonDetail: vi.fn(),
	listProposals: vi.fn()
}));
const navigation = vi.hoisted(() => ({
	page: { url: new URL('http://localhost/sessions/improvement') }
}));
vi.mock('$app/state', () => ({ page: navigation.page }));
vi.mock('$app/navigation', () => ({ goto: vi.fn().mockResolvedValue(undefined) }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));
vi.mock('$lib/api/improvement', async (original) => ({
	...(await original<typeof import('$lib/api/improvement')>()),
	...api
}));
vi.mock('$lib/api/directiveProposals', async (original) => ({
	...(await original<typeof import('$lib/api/directiveProposals')>()),
	listProposals: api.listProposals
}));

import Page from './+page.svelte';
import { load, type ImprovementPageData } from './+page';

type Part = keyof ImprovementPageData;
type Answers = { [P in Part]: Awaited<ImprovementPageData[P]> };

const CALLS: Record<Part, ReturnType<typeof vi.fn>> = {
	candidates: api.listLessonCandidates,
	proposals: api.listProposals,
	summary: api.getImprovementSummary,
	actions: api.listActionEffects,
	trend: api.getCorrectionTrend,
	repeats: api.getRepeats,
	finishChecks: api.getFinishChecks
};
const PARTS = Object.keys(CALLS) as Part[];

const ANSWERS: Answers = {
	candidates: { candidates: LESSON_CANDIDATES },
	proposals: { proposals: DIRECTIVE_PROPOSALS, next_cursor: null },
	summary: IMPROVEMENT_SUMMARY,
	actions: { actions: ACTION_EFFECTS },
	trend: TREND_RESPONSE,
	repeats: REPEATS,
	finishChecks: WEEK_WITH_FINDS
};

let answer: { [P in Part]: (value: Answers[P]) => void };
let fail: Record<Part, (why: string) => void>;

function hold(part: Part): Promise<unknown> {
	return new Promise((resolve, reject) => {
		answer = { ...answer, [part]: resolve };
		fail = { ...fail, [part]: (why: string) => reject(new Error(why)) };
	});
}

async function open(): Promise<void> {
	const data = await (
		load as unknown as () => ImprovementPageData | Promise<ImprovementPageData>
	)();
	render(Page, { data });
}

/** A status region that has nothing to say yet is left out. */
const loadingWords = () =>
	screen
		.getAllByRole('status')
		.map((e) => e.textContent)
		.filter((words) => words !== '');
const openTab = () => screen.getByRole('tab', { selected: true }).textContent;
const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
	navigation.page.url = new URL('http://localhost/sessions/improvement');
	for (const part of PARTS) CALLS[part].mockReset().mockImplementation(() => hold(part));
	vi.stubGlobal('fetch', vi.fn().mockResolvedValue({ ok: false, status: 503 }));
	Element.prototype.scrollIntoView = vi.fn();
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
			disconnect() {}
		}
	);
});

afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
});

describe('What the judge did, while it loads', () => {
	it('is drawn before any request has answered, and claims nothing yet', async () => {
		await open();

		expect(screen.getByRole('heading', { level: 1, name: 'What the judge did' })).toBeTruthy();
		for (const name of ['Waiting for you', 'What you keep saying', 'Is it getting better'])
			expect(screen.getByRole('heading', { name })).toBeTruthy();
		expect(loadingWords()).toEqual([
			'Loading lessons…',
			'Loading what you keep saying…',
			'Loading what sessions had left out…',
			'Loading the trend…',
			'Loading what each action has done…'
		]);
		expect(screen.getByRole('button', { name: 'Lessons: still loading. Show them' })).toBeTruthy();
		expect(document.body.textContent).not.toMatch(/No lessons|Nothing you have said|Not enough/);
		expect(screen.queryByRole('alert')).toBeNull();
	});

	it('fills in each part when its own answer arrives', async () => {
		await open();

		answer.actions(ANSWERS.actions);
		await screen.findByText(/What each action has done · 5/);
		expect(loadingWords()).not.toContain('Loading what each action has done…');
		expect(loadingWords()).toContain('Loading the trend…');

		answer.finishChecks(ANSWERS.finishChecks);
		await screen.findByText('27 of 39 checks');

		answer.candidates(ANSWERS.candidates);
		await screen.findByText('Leave the code better than you found it.');
		expect(screen.getByRole('button', { name: 'Lessons: 4. Show them' })).toBeTruthy();
		expect(screen.getByRole('button', { name: /^Directives: still loading/ })).toBeTruthy();
		expect(loadingWords()).toContain('Loading what you keep saying…');
	});

	it('says in its own place that one part failed, and loads only that part again', async () => {
		await open();
		for (const part of PARTS.filter((p) => p !== 'trend')) answer[part](ANSWERS[part] as never);
		fail.trend('the database did not answer');

		const trend = screen.getByRole('region', { name: 'Weekly corrected share trend' });
		const alert = await within(trend).findByRole('alert');
		expect(alert.textContent).toContain('the database did not answer');
		expect(screen.getAllByRole('alert')).toHaveLength(1);
		expect(screen.getByText('Leave the code better than you found it.')).toBeTruthy();
		expect(screen.getByText('27 of 39 checks')).toBeTruthy();

		await fireEvent.click(within(alert).getByRole('button', { name: 'Retry' }));
		expect(within(trend).getByRole('status').textContent).toBe('Loading the trend…');
		answer.trend(ANSWERS.trend);
		await within(trend).findByText(/25% of turns labelled Corrected/);
		expect(PARTS.map((part) => CALLS[part].mock.calls.length)).toEqual([1, 1, 1, 1, 2, 1, 1]);
	});

	it("keeps the lists' counts and the trend in the strip when the summary failed", async () => {
		await open();
		answer.candidates(ANSWERS.candidates);
		answer.trend(ANSWERS.trend);
		fail.summary('the database did not answer');

		const alert = await screen.findByRole('alert');
		expect(alert.textContent).toContain('Could not load the lessons approved and rejected');
		expect(screen.getByRole('button', { name: 'Lessons: 4. Show them' })).toBeTruthy();
		expect(screen.getByText(/of 283 judged turns/)).toBeTruthy();
		expect(screen.getByText('Not loaded')).toBeTruthy();
	});
});

describe('a lesson whose reply got lost', () => {
	/** The stub of `fetch` answers like a server in front of a mike that is gone. */
	async function press(button: 'Approve' | 'Reject', stage: 'raw' | 'daily' | 'archived') {
		api.getLessonDetail.mockReset().mockResolvedValue({ ...LESSON_DETAIL_RAW, stage });
		await open();
		answer.candidates(ANSWERS.candidates);
		await screen.findByText('Leave the code better than you found it.');
		const row = screen.getAllByRole('article')[0]!;
		await fireEvent.click(within(row).getByRole('button', { name: button }));
		if (button === 'Reject')
			await fireEvent.click(await within(row).findByRole('button', { name: 'Just wrong' }));
		return within(row);
	}

	it.each([
		['Approve', 'daily', 'Approved'],
		['Reject', 'archived', 'Rejected'],
		['Reject', 'daily', 'Approved']
	] as const)('is shown as it was stored: %s, then %s', async (button, stage, shown) => {
		const row = await press(button, stage);

		expect(await row.findByText(shown)).toBeTruthy();
		expect(row.queryByRole('alert')).toBeNull();
		expect(screen.getByRole('button', { name: /^Lessons: 3\./ })).toBeTruthy();
		expect(
			await screen.findByText(new RegExp(`^Lesson \\d+ ${shown.toLowerCase()}\\.$`))
		).toBeTruthy();
		await waitFor(() =>
			expect(row.queryAllByRole('button', { name: /chosen/ })).toHaveLength(
				shown === 'Rejected' ? 1 : 0
			)
		);
		await waitFor(() =>
			expect(document.activeElement).toBe(
				row.getAllByRole('button', { expanded: button === 'Reject' })[0]
			)
		);
	});

	it('keeps the sentence while it still waits', async () => {
		const row = await press('Approve', 'raw');

		expect((await row.findByRole('alert')).textContent).toBe(
			'mike did not answer, so this may not have been saved.'
		);
		expect(row.getByRole('button', { name: 'Approve' }).getAttribute('aria-disabled')).toBe(
			'false'
		);
	});
});

describe('the tab the page opens on', () => {
	it('is Lessons when lessons wait, also when the directives are there first', async () => {
		await open();
		answer.summary(ANSWERS.summary);
		answer.proposals(ANSWERS.proposals);
		await vi.waitFor(() =>
			expect(screen.getByRole('button', { name: /^Directives: 1\./ })).toBeTruthy()
		);
		expect(openTab()).toMatch(/^Lessons/);

		answer.candidates(ANSWERS.candidates);
		await screen.findByText('Leave the code better than you found it.');
		expect(openTab()).toBe('Lessons4');
	});

	it('is Directives when no lesson waits, and Lessons says nothing before that is known', async () => {
		await open();
		answer.candidates({ candidates: [] });
		await settle();
		expect(openTab()).toMatch(/^Lessons/);
		expect(document.body.textContent).not.toContain('No lessons are waiting on you.');
		expect(loadingWords()).toContain('Loading directives…');
		expect(loadingWords()).not.toContain('Loading lessons…');

		answer.proposals(ANSWERS.proposals);
		await vi.waitFor(() => expect(openTab()).toBe('Directives1'));
	});

	it('is Lessons when nothing waits at all', async () => {
		await open();
		answer.candidates({ candidates: [] });
		answer.proposals({ proposals: [], next_cursor: null });
		await screen.findByText('No lessons are waiting on you.');
		expect(openTab()).toBe('Lessons0');
	});

	it('keeps the height of Directives apart from that of Lessons once it was picked', async () => {
		await open();
		const waitingPart = () =>
			document.querySelector('[data-slot="waiting-for-you"]')?.closest('[data-part]');
		expect(waitingPart()?.getAttribute('data-part')).toBe('waiting');
		await fireEvent.click(screen.getByRole('button', { name: /^Directives: still loading/ }));
		await vi.waitFor(() => expect(waitingPart()?.getAttribute('data-part')).toBe('directives'));
	});

	it('stays the one the operator picked while the counts were loading', async () => {
		await open();
		await fireEvent.click(screen.getByRole('button', { name: /^Lessons: still loading/ }));
		answer.candidates({ candidates: [] });
		answer.proposals(ANSWERS.proposals);
		await screen.findByText('No lessons are waiting on you.');
		expect(openTab()).toBe('Lessons0');
	});
});
