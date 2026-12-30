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
import type { PointDetail } from '$lib/api/decisions';
import { __resetApiCacheForTests, invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';
import { decisionsAnswer, type Answer } from '$lib/decisions/__fixtures__/api';
import { detailFixture, NOW, without } from '$lib/decisions/__fixtures__/points';
import { QUESTIONS_IN_PARTS } from '$lib/decisions/__fixtures__/records';
import { openAt, page } from '$lib/test-support/navigation.svelte';

vi.mock('$app/state', async () => await import('$lib/test-support/navigation.svelte'));
vi.mock('$app/navigation', async () => await import('$lib/test-support/navigation.svelte'));

import Page from './+page.svelte';

// Answers come from the fixtures at once; a busy machine may still be slow to draw them.
configure({ asyncUtilTimeout: 15_000 });

let answer: (path: string, method: string) => Answer | null;

const text = () => document.body.textContent?.replace(/\s+/g, ' ') ?? '';

/** The words of some cells of each row, with a space where one line ends and the next begins. */
const tableRows = (name: string, cells: number[]) =>
	within(screen.getByRole('table', { name }))
		.getAllByRole('row')
		.slice(1)
		.map((r) => r.querySelectorAll('td'))
		.map((all) =>
			cells.map((at) =>
				all[at]?.innerHTML
					.replace(/<[^>]*>/g, ' ')
					.replace(/\s+/g, ' ')
					.trim()
			)
		);

/** Answers with this point in place of the fixture of the same name. */
function answerWith(point: () => PointDetail): void {
	answer = (path) =>
		path.includes(`/points/${point().point}?`) ? { body: point() } : decisionsAnswer(path);
}

async function open(point: string, search = ''): Promise<void> {
	openAt(`/decisions/${point}${search}`, { point });
	render(Page);
	await waitFor(() => expect(document.querySelector('[data-slot="skeleton"]')).toBeNull());
}

beforeEach(() => {
	__resetApiCacheForTests();
	answer = (path) => decisionsAnswer(path);
	Element.prototype.scrollIntoView = vi.fn();
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
			disconnect() {}
		}
	);
	vi.useFakeTimers({ toFake: ['Date'], now: NOW });
	vi.stubGlobal(
		'fetch',
		vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
			const { status = 200, body } = answer(String(input), init?.method ?? 'GET') ?? {
				status: 404,
				body: {}
			};
			return new Response(JSON.stringify(body), { status });
		})
	);
});

afterEach(async () => {
	cleanup();
	vi.useRealTimers();
	vi.unstubAllGlobals();
	await invalidateApiCache('');
});

describe('overview', () => {
	it('says what the point decides and follows its questions to their results', async () => {
		await open('supply_verdict');
		expect(screen.getByRole('heading', { level: 1 }).textContent?.trim()).toBe('Supply verdict');
		expect(text()).toContain('Unresolved. No proven case yet.');
		expect(text()).toContain('Did the session follow the lesson or card it was given?');
		expect(text()).toContain('Supplied item ID, observation window, axis');
		expect(text()).toContain('540 already judged, 45 the session had ended');
		expect(text()).toContain('12 timed out, 881 not sent');
		expect(text()).toContain('No receipt is recorded for this point yet.');
		const versions = screen.getByRole('table', { name: 'Time by version' });
		expect(within(versions).getAllByRole('row')).toHaveLength(3);
	});

	it('shows who used the answers and what became of them', async () => {
		await open('turn_judge');
		const table = screen.getByRole('table', { name: 'What was done with the answers' });
		const rows = within(table).getAllByRole('row').slice(1);
		expect(
			rows.map((r) => {
				const [by, did, times, arrived, not, changed] = r.querySelectorAll('td');
				return [by, did, times, arrived, not, changed].map((td) => td?.textContent?.trim());
			})
		).toEqual([
			['Turn history', 'Labelled', '61', '59', '2', '4'],
			['Unmet asks', 'Listed again', '29', '28', '1', '0']
		]);
		cleanup();
		await open('change_author');
		expect(text()).toContain('No use of an answer is recorded for this point yet.');
	});

	it('follows the link to the weeks once they are there', async () => {
		await open('turn_judge', '?tab=overview#weeks');
		await waitFor(() => expect(Element.prototype.scrollIntoView).toHaveBeenCalledTimes(1));
		expect(text()).toContain('Same answer on corrections');
	});

	it('names a learned model that answered last', async () => {
		await open('session_judge');
		const by = [...document.querySelectorAll('dt')].find((dt) => dt.textContent === 'Answered by');
		expect(by?.nextElementSibling?.textContent).toContain('learned model');
	});

	it('explains a point that was never asked, and one not asked in the window', async () => {
		await open('gate_blame');
		expect(text()).toContain('mike has not reached this point yet.');
		expect(text()).toContain('Never asked');
		cleanup();
		await open('weasel_after');
		expect(text()).toContain('No calls in the last 7 days. Last asked 15 Nov.');
	});

	it('saves a mode, and goes back to the old one when it is refused', async () => {
		let mode = 'on';
		let refuse = false;
		answer = (path, method) => {
			if (method === 'PATCH') {
				if (refuse) return { status: 400, body: { error: 'not now' } };
				mode = 'off';
				return { body: {} };
			}
			const found = decisionsAnswer(path);
			if (!path.includes('/points/change_author')) return found;
			const point = found?.body as PointDetail;
			return { body: { ...point, policy: { ...point.policy, mode } } };
		};
		await open('change_author');
		const select = () => screen.getByRole<HTMLSelectElement>('combobox', { name: /mode$/ });
		await fireEvent.change(select(), { target: { value: 'off' } });
		await waitFor(() => expect(select().disabled).toBe(false));
		expect(select().value).toBe('off');
		refuse = true;
		await fireEvent.change(select(), { target: { value: 'shadow' } });
		await screen.findByText('Could not save the mode: not now');
		expect(select().value).toBe('off');
	});

	it('compares the time with the model before, and prompts with their target', async () => {
		await open('lesson_supply');
		expect(text()).toContain('Before: Jev, 363 ms, 95% within 877 ms');
		const table = screen.getByRole('table', { name: 'Prompts answered in time' });
		expect(tableRows('Time by version', [0])).toHaveLength(1);
		expect(
			within(table)
				.getAllByRole('row')
				.slice(1)
				.map((r) => [1, 2].map((at) => r.querySelectorAll('td')[at]?.textContent?.trim()))
		).toEqual([
			['97 of 100 within 600 ms', 'Met'],
			['87 of 100 within 600 ms', 'Not met'],
			['31 of 31 within 600 ms', 'not enough prompts yet'],
			[undefined, undefined],
			['71 of 100 within 600 ms', 'no target']
		]);
		expect(within(table).getByRole('rowheader').textContent).toBe('After a tool step');
	});

	it('gives the time of the model before once', async () => {
		const supply = detailFixture('lesson_supply');
		const [call] = supply.versions;
		if (!call) throw new Error('No version in the fixture');
		answerWith(() => ({ ...supply, versions: [call, { ...call, model: 'jev' }] }));
		await open('lesson_supply');
		expect(tableRows('Time by version', [0])).toHaveLength(2);
		expect(text()).not.toContain('Before:');
	});

	it('counts what sessions did with held lessons, and claims no difference yet', async () => {
		await open('lesson_supply');
		await screen.findByRole('table', { name: 'Held lessons that were sent anyway' });
		expect(tableRows('Held lessons that were sent anyway', [0, 1, 2, 3])).toEqual([
			[
				'The session ran a command or tool that the lesson orders.',
				'9 did 12 of 15 seen',
				'6 did 17 of 18 seen',
				'Too few sessions yet (11 of 30)'
			],
			[
				'The session ran a command or tool that the lesson bans.',
				'0 did 4 of 4 seen',
				'1 did 5 of 6 seen',
				'Too few sessions yet (4 of 30)'
			],
			[
				'It ran what the lesson orders after the window, before its context ended.',
				'2 did 7 of 15 seen',
				'1 did 9 of 18 seen',
				'Too few sessions yet (6 of 30)'
			],
			[undefined, undefined, undefined, undefined],
			[
				'The session ran a command or tool that the lesson orders.',
				'6 did 8 of 9 seen',
				'4 did 10 of 10 seen',
				'Too few sessions yet (7 of 30)'
			]
		]);
	});

	it.each([
		['fails', { status: 500, body: { error: 'the database is away' } }],
		['is missing', { status: 404, body: {} }],
		['does not compare them', { body: { receipts: {} } }]
	])('leaves held lessons out when the route %s', async (_, given: Answer) => {
		const asked: string[] = [];
		answer = (path) => {
			if (!path.startsWith('/api/supplied-items/')) return decisionsAnswer(path);
			asked.push(path);
			return given;
		};
		await open('lesson_supply');
		await waitFor(() => expect(asked).toEqual(['/api/supplied-items/figures?days=90']));
		await screen.findByRole('table', { name: 'By week' });
		expect(text()).not.toContain('Held lessons that were sent anyway');
		expect(screen.getByRole('table', { name: 'Prompts answered in time' })).toBeTruthy();
		expect(screen.queryByText('the database is away')).toBeNull();
	});

	it('leaves the mode of a fleet point to its fleet', async () => {
		await open('fleet_triage');
		expect(text()).toContain('On, set per fleet');
		expect(text()).toContain('Off in fleet search, for indexer');
		expect(screen.queryByRole('combobox', { name: /mode$/ })).toBeNull();
	});
});

describe('evidence, learning and questions', () => {
	it('keeps four kinds of evidence apart', async () => {
		await open('turn_judge', '?tab=evidence');
		const part = (name: string) => screen.getByRole('region', { name });
		expect(part('Proven').textContent).toContain('124 of 142 proven right');
		expect(part('Proven').textContent).toContain('A reply that names the turn it corrects.');
		expect(part('Clues').textContent).toContain('24 for, 4 against');
		expect(part('Clues').textContent).not.toContain('%');
		expect(part('Same answer as a reviewer').textContent).toContain('Claude 88 of 97');
		expect(part('Same answer as a reviewer').textContent).toContain(
			'only cases the judge was unsure about, not counted above'
		);
		const counts = within(part('Proven')).getAllByRole('row').slice(1);
		expect(counts).toHaveLength(3);
		expect(tableRows('Proven', [0, 1, 3])).toEqual([
			[
				'operator_reply A reply that names the turn it corrects.',
				'you',
				'yes 34 right 6 wrong no 0 right'
			],
			[
				'accepted_work Work built on the turn without a change.',
				'session',
				'yes 0 right no 87 right 11 wrong'
			],
			[
				'reverted_change A commit that takes the change back.',
				'git',
				'yes 3 right 1 wrong no 0 right'
			]
		]);
		expect(part('Outcome not known').textContent).toContain('47');
	});

	it('shows what was proven, where it comes from and every change', async () => {
		await open('turn_judge', '?tab=learning');
		const examples = screen.getByRole('table', { name: 'Examples' });
		expect(
			within(examples)
				.getAllByRole('row')
				.map((r) => r.textContent?.includes('only for testing'))
		).toEqual([false, false, false, true]);
		const sources = within(screen.getByRole('table', { name: 'Sources' }));
		expect(
			sources.getAllByRole('rowheader').map((r) => r.textContent?.replace(/\s+/g, ' ').trim())
		).toEqual([
			'operator_reply you training and testing The reply says what was wrong.',
			'reverted_change git only for testing It finds wrong turns only, so training on it would lean one way.',
			'decision_page_review writer not known kept, not used The page shows the answer while the review is written.'
		]);
		expect(screen.getAllByRole('heading', { level: 2 }).map((h) => h.textContent?.trim())).toEqual([
			'Changes',
			'Examples',
			'Sources'
		]);
		expect(screen.getAllByText('Reversed')).toHaveLength(1);
	});

	it('names the versions that were asked when none of the present ones was', async () => {
		const judge = detailFixture('turn_judge');
		const [call] = judge.versions;
		if (!call) throw new Error('No version in the fixture');
		answerWith(() => ({
			...judge,
			variants: ['turn_judge_v5', 'turn_judge_program_v3'],
			questions: [],
			versions: ['turn_judge_v4', 'turn_judge_v3'].map((question_set, at) => ({
				...call,
				question_set,
				calls: 40 + at,
				answered: 39 + at
			}))
		}));
		await open('turn_judge', '?tab=questions');
		const present = within(screen.getByRole('region', { name: 'Present versions' }));
		expect(present.getByText('These versions have not been asked yet.')).toBeTruthy();
		expect(present.getAllByRole('listitem').map((item) => item.textContent)).toEqual([
			'turn_judge_v5',
			'turn_judge_program_v3'
		]);
		expect(tableRows('Versions asked', [0, 2, 3])).toEqual([
			['turn_judge_v4', '40', '39'],
			['turn_judge_v3', '41', '40']
		]);
	});

	it('shows the whole text of each version', async () => {
		await open('supply_verdict', '?tab=questions');
		expect(screen.getByRole('heading', { name: 'supply_verdict_program_v1' })).toBeTruthy();
		expect(text()).toContain('It asks for a change to work the turn already reported as done.');
		expect(text()).toContain('All of it.');
	});

	it('shows a version whose questions are stored in parts, and names no single case', async () => {
		const judge = detailFixture('turn_judge');
		const [version] = detailFixture('supply_verdict').questions ?? [];
		if (!version) throw new Error('no version');
		const parts = { ...version, question_set: 'turn_judge_v3', questions: QUESTIONS_IN_PARTS };
		const held = { ...parts, hash: 'held', text_held: 'left_out' as const };
		const step = { type: 'noul' as const, instructions: '' };
		answerWith(() => ({
			...judge,
			questions: [parts, { ...held, questions: { step_1336603: step } }]
		}));
		await open('turn_judge', '?tab=questions');
		expect(text()).toContain(
			'Does the next message ask again for the same thing? Note: A next step does not count.'
		);
		expect(text()).toContain('It points at a fault. Examples: “the kiln is still cold”');
		expect(text()).not.toMatch(/\[object|It asks|step_1336603/);
	});

	it.each(['evidence', 'learning', 'questions'])('says what is missing on %s', async (tab) => {
		await open('gate_blame', `?tab=${tab}`);
		expect(text()).toMatch(
			{
				evidence: /No proven cases yet\.(?! Proof needed)/,
				learning: /No change of model is recorded here/,
				questions: /These versions have not been asked yet/
			}[tab] as RegExp
		);
	});
});

describe('decisions', () => {
	it('lists them, filters them and loads more', async () => {
		await open('mail_reply_link', '?tab=decisions');
		const table = screen.getByRole('table', { name: 'Decisions' });
		const rows = within(table).getAllByRole('row').slice(1);
		expect(rows.map((r) => r.querySelectorAll('td')[1]?.textContent?.trim())).toEqual([
			'm3 35%',
			'yes >99%',
			'm3 35%',
			'5 questions',
			'Timed out',
			'm3 35%'
		]);
		expect(rows.map((r) => r.querySelectorAll('td')[3]?.textContent?.trim())).toEqual([
			'proven wrong, git',
			'against, session',
			'different, Claude',
			'none',
			'none',
			'none'
		]);
		expect(rows[0]?.querySelector('a')?.getAttribute('href')).toBe(
			'/decisions/mail_reply_link/9010'
		);
		await fireEvent.click(screen.getByRole('button', { name: 'Load more' }));
		await waitFor(() => expect(screen.queryByRole('button', { name: 'Load more' })).toBeNull());
		await fireEvent.click(screen.getByRole('button', { name: 'Wrong' }));
		expect(page.url.search).toBe('?tab=decisions&show=wrong');
		expect(text()).toContain('Later proof or a later label disagrees.');
		expect(screen.getByRole('columnheader', { name: 'Evidence' })).toBeTruthy();
		for (const name of ['Failed', 'Unlabelled']) {
			await fireEvent.click(screen.getByRole('button', { name }));
			expect(screen.queryByRole('columnheader', { name: 'Evidence' })).toBeNull();
		}
	});
});

describe('names and fields the page cannot use', () => {
	it('says of a retired and of an unknown name what it is', async () => {
		await open('verifier_precheck');
		await screen.findByText('verifier_precheck is retired');
		cleanup();
		await open('nothing_like_it');
		await screen.findByText('No decision point is called nothing_like_it');
	});

	it('tells a mike without these routes from an unknown name', async () => {
		answer = () => ({ status: 404, body: {} });
		openAt('/decisions/turn_judge', { point: 'turn_judge' });
		render(Page);
		await screen.findByText('This mike has no decisions data');
	});

	it('shows a failed read and reads again', async () => {
		answer = () => ({ status: 503, body: { error: 'the database is away' } });
		openAt('/decisions/turn_judge', { point: 'turn_judge' });
		render(Page);
		await screen.findByText('Could not load turn_judge');
		expect(text()).toContain('the database is away');
		answer = (path) => decisionsAnswer(path);
		await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
		await screen.findByText('Unresolved.');
		expect(text()).not.toContain('Could not load');
	});

	it('works with a mike older than the exceptions, the times before and the counts of the window', async () => {
		const judge = detailFixture('turn_judge');
		answer = (path) =>
			path.includes('/points/turn_judge?')
				? {
						body: {
							...without(without(judge, 'earlier'), 'prompt_times'),
							policy: without(judge.policy, 'exceptions'),
							label_sources: judge.label_sources.map((row) => without(row, 'counted')),
							training: judge.training.map((row) =>
								without(without(row, 'window_answered'), 'window_answered_right')
							)
						}
					}
				: decisionsAnswer(path);
		await open('turn_judge');
		expect(text()).not.toContain('Before:');
		await fireEvent.click(screen.getByRole('tab', { name: 'Evidence' }));
		expect(await screen.findByTitle('124 of 142 proven right')).toBeTruthy();
		await fireEvent.click(screen.getByRole('tab', { name: 'Learning' }));
		expect(await screen.findByRole('table', { name: 'Examples' })).toBeTruthy();
	});

	const FIELDS = Object.keys(detailFixture('turn_judge')) as (keyof PointDetail)[];
	it.each(FIELDS)('draws every tab without %s', async (field) => {
		answer = (path) =>
			path.includes('/points/turn_judge?')
				? { body: without(detailFixture('turn_judge'), field) }
				: decisionsAnswer(path);
		await open('turn_judge');
		for (const name of ['Evidence', 'Learning', 'Questions', 'Overview']) {
			const tab = screen.getByRole('tab', { name });
			await fireEvent.click(tab);
			await waitFor(() => expect(tab.getAttribute('aria-selected')).toBe('true'));
			expect(document.querySelector('.mech-group section, .mech-group p')).not.toBeNull();
		}
	});
});
