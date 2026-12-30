// @vitest-environment jsdom
import { cleanup, configure, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Question, RecordDetail, Review } from '$lib/api/decisions';
import { __resetApiCacheForTests, invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';
import { decisionsAnswer, type Answer } from '$lib/decisions/__fixtures__/api';
import { NOW, without } from '$lib/decisions/__fixtures__/points';
import {
	partsFixture,
	recordFixture,
	reviewFixture,
	severalQuestionsFixture
} from '$lib/decisions/__fixtures__/records';
import { openAt, page } from '$lib/test-support/navigation.svelte';

vi.mock('$app/state', async () => await import('$lib/test-support/navigation.svelte'));
vi.mock('$app/navigation', async () => await import('$lib/test-support/navigation.svelte'));

import Page from './+page.svelte';

// Answers come from the fixtures at once; a busy machine may still be slow to draw them.
configure({ asyncUtilTimeout: 15_000 });

interface Sent {
	method: string;
	path: string;
	body: unknown;
}
let sent: Sent[] = [];
let answer: (path: string, method: string) => Answer | null;

const text = () => document.body.textContent?.replace(/\s+/g, ' ') ?? '';
const fact = (name: string) =>
	[...document.querySelectorAll('[data-slot="overview-band"] dt')].find(
		(dt) => dt.textContent === name
	)?.nextElementSibling?.textContent;

async function open(record: string, point = 'mail_reply_link', search = ''): Promise<void> {
	openAt(`/decisions/${point}/${record}${search}`, { point, record });
	render(Page);
	await waitFor(() => expect(document.querySelector('[data-slot="skeleton"]')).toBeNull());
}

beforeEach(() => {
	__resetApiCacheForTests();
	sent = [];
	answer = (path) => decisionsAnswer(path);
	Element.prototype.scrollIntoView = vi.fn();
	vi.useFakeTimers({ toFake: ['Date'], now: NOW });
	vi.stubGlobal(
		'fetch',
		vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
			const [path, method] = [String(input), init?.method ?? 'GET'];
			if (method !== 'GET')
				sent.push({ method, path, body: init?.body ? JSON.parse(String(init.body)) : null });
			const { status = 200, body } = answer(path, method) ?? { status: 404, body: {} };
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

describe('a decision', () => {
	it.each([
		['one question', ['asks_again'], 'Does the next message ask again for the same thing? Note:'],
		['two', undefined, 'It points at a fault. Examples: “the kiln is still cold”, “wrong glaze”.']
	])('opens with %s that is stored in parts', async (_, keys, words) => {
		answer = (path) =>
			path.includes('/records/9011') ? { body: partsFixture(keys) } : decisionsAnswer(path);
		await open('9011', 'turn_judge');
		expect(text()).toContain(words);
		expect(text()).not.toContain('[object');
	});

	it('shows what was asked, answered, used and seen afterwards', async () => {
		await open('9010', 'mail_reply_link', '?show=wrong');
		expect(text()).toContain('Which earlier message does this reply answer?');
		expect(fact('Model answered')).toBe('m3, 35%');
		expect(fact('mike did')).toBe('Chosen');
		expect(fact('Took effect')).toBe('Yes');
		const options = [...document.querySelectorAll('[data-option]')];
		expect(options.map((o) => o.getAttribute('data-option'))).toEqual(['m1', 'm10', 'm2', 'm3']);
		expect(document.querySelector('[data-chosen]')?.textContent).toContain('m3, chosen');
		expect(text()).toContain('left out by the time limit of two days');
		expect(text()).toContain('The reply names the port');
		expect(text()).toContain('Arrived at the thread of m2');
		expect(text()).toContain('Proven wrong. Right answer: m2');
		expect(text()).toContain('Claude answered m2');
		expect(text()).toContain('Points to right');
		expect(
			screen.getAllByRole('link', { name: 'Mail reply linkage' })[0]?.getAttribute('href')
		).toBe('/decisions/mail_reply_link?tab=decisions&show=wrong');
	});

	it('opens an old decision that a learned model answered', async () => {
		await open('9012');
		const said = Object.fromEntries(
			[...document.querySelectorAll('dl.terms dt')].map((dt) => [
				dt.textContent,
				dt.nextElementSibling?.textContent?.replace(/\s+/g, ' ').trim()
			])
		);
		expect(said).toMatchObject({
			'Model answered': 'm3, 35%',
			'mike used': 'm3',
			'Decided by': 'learned model',
			'Compared with': "mike's model: m2, 44%"
		});
	});

	it('shows several questions, and one that got no answer', async () => {
		await open('9007');
		expect(fact('Model answered')).toBe('3 questions');
		expect(text()).toContain('The reason was not recorded.');
		const rows = [...document.querySelectorAll('[data-question]')].map((row) => {
			const [question, answered, used, , receipt] = row.querySelectorAll('td');
			return [question, answered, used, receipt].map((td) =>
				td?.textContent?.replace(/\s+/g, ' ').trim()
			);
		});
		expect(rows).toEqual([
			['corrected', 'yes 83% no 17%', 'yes', 'none for this question'],
			['reaction', 'corrected >99% accepted <1%', 'accepted', 'none for this question'],
			['done', '1.2 83%', 'not recorded', 'none for this question']
		]);
		expect(text()).toContain('This was recorded before mike noted what it left out.');
		expect(text()).not.toContain('never trains a model');
		cleanup();
		await open('9006');
		expect(fact('Model answered')).toBe('Timed out');
		expect(text()).toContain('No answer: Timed out.');
		expect(screen.queryByRole('link', { name: 'Session' })).toBeNull();
	});

	it.each([
		['one question', recordFixture({ reviews: [reviewFixture()] })],
		['several questions', severalQuestionsFixture()]
	])('keeps the answer and says why the text is not shown, with %s', async (_, full) => {
		const questions = Object.fromEntries(
			Object.entries(full.questions).map(([key, { type }]) => [key, { type } as Question])
		);
		const held = { ...full, facts: {}, questions, text_held: 'sources_not_known' as const };
		answer = (path) => (path.includes('/records/') ? { body: held } : decisionsAnswer(path));
		await open('9010');
		expect(text()).toContain(
			'The question and the facts are not shown: this older decision does not say whose words it holds.'
		);
		expect(text()).not.toContain('No facts were given');
		expect(screen.queryByRole('heading', { name: 'Facts given' })).toBeNull();
		expect(screen.queryByRole('button', { name: 'Mark as a mistake' })).toBeNull();
		expect(screen.queryByRole('button', { name: /^Edit/ })).toBeNull();
		expect(screen.queryAllByRole('button', { name: 'Remove' })).toHaveLength(
			(full.reviews ?? []).length
		);
		expect(text()).not.toContain('"type"');
	});

	it('takes the facts away when a later read holds them back, and brings them back', async () => {
		const full = recordFixture();
		let body: RecordDetail = full;
		answer = (path) => (path.includes('/records/') ? { body } : decisionsAnswer(path));
		const again = async (next: RecordDetail) => {
			body = next;
			await invalidateApiCache('/api/decisions');
			document.dispatchEvent(new Event('visibilitychange'));
		};
		await open('9010');
		expect(screen.getByRole('heading', { name: 'Facts given' })).toBeTruthy();

		await again({ ...full, facts: {}, text_held: 'left_out' });
		await screen.findByText(/this decision holds words of a session or turn/);
		expect(screen.queryByRole('heading', { name: 'Facts given' })).toBeNull();
		expect(text()).not.toContain('No facts were given');

		await again(full);
		await screen.findByRole('heading', { name: 'Facts given' });
	});

	it('goes to the point the decision belongs to', async () => {
		await open('9010', 'turn_judge');
		await waitFor(() => expect(page.url.pathname).toBe('/decisions/mail_reply_link/9010'));
	});

	it('says when a decision is not kept, and when this mike has none', async () => {
		await open('12');
		await screen.findByText('Decision 12 is not kept');
		cleanup();
		answer = () => ({ status: 404, body: {} });
		await open('9010');
		await screen.findByText('This mike has no decisions data');
	});

	it('shows a failed read and reads again', async () => {
		answer = () => ({ status: 503, body: { error: 'the database is away' } });
		openAt('/decisions/mail_reply_link/9010', { point: 'mail_reply_link', record: '9010' });
		render(Page);
		await screen.findByText('Could not load decision 9010');
		expect(text()).toContain('the database is away');
		answer = (path) => decisionsAnswer(path);
		await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
		await waitFor(() => expect(fact('Model answered')).toBe('m3, 35%'));
		expect(screen.queryByRole('alert')).toBeNull();
	});

	const FIELDS = Object.keys(recordFixture()) as (keyof RecordDetail)[];
	it.each(FIELDS)('draws without %s', async (field) => {
		answer = (path) =>
			path.includes('/records/')
				? { body: without(recordFixture(), field) }
				: decisionsAnswer(path);
		await open('9010');
		expect(screen.getByRole('region', { name: 'Later evidence' })).toBeTruthy();
	});
});

describe('a review', () => {
	let reviews: Review[] = [];
	let refuse: string | null = null;
	beforeEach(() => {
		reviews = [];
		refuse = null;
		answer = (path, method) => {
			if (method === 'GET') return decisionsAnswer(path, reviews);
			if (refuse !== null) return { status: 400, body: { error: refuse } };
			reviews = method === 'DELETE' ? [] : [reviewFixture()];
			return { body: { reviews } };
		};
	});
	const choose = (name: string, value: string) =>
		fireEvent.change(screen.getByRole('combobox', { name }), { target: { value } });
	const save = () => screen.getByRole<HTMLButtonElement>('button', { name: 'Save' });

	it('needs an answer and a cause, survives a refusal, and is stored, edited and removed', async () => {
		await open('9010');
		expect(text()).toContain('This review is kept apart and never trains a model');
		expect(save().disabled).toBe(true);
		await fireEvent.click(screen.getByRole('radio', { name: 'Right answer' }));
		await choose('The right answer', 'm2');
		expect(save().disabled).toBe(true);
		await choose('Cause', 'wording');
		const remedy = screen.getByRole<HTMLTextAreaElement>('textbox');
		await fireEvent.input(remedy, { target: { value: 'Names the sender.' } });

		refuse = 'the database is away';
		await fireEvent.click(save());
		await screen.findByText('Could not save the review: the database is away');
		expect(screen.getByRole<HTMLTextAreaElement>('textbox').value).toBe('Names the sender.');

		refuse = null;
		await fireEvent.click(save());
		await screen.findByRole('button', { name: 'Remove' });
		expect(sent.at(-1)).toEqual({
			method: 'POST',
			path: '/api/decisions/records/9010/review',
			body: {
				question_key: 'parent',
				corrected: 'm2',
				cause: 'wording',
				remedy: 'Names the sender.'
			}
		});
		expect(text()).toContain('Since this review: 3 of 4 checked decisions right.');

		await fireEvent.click(screen.getByRole('button', { name: 'Edit review' }));
		expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Right answer' }).checked).toBe(
			true
		);
		await fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

		await fireEvent.click(screen.getByRole('button', { name: 'Remove' }));
		expect(text()).toContain('Remove this review?');
		await fireEvent.click(screen.getByRole('button', { name: 'Remove' }));
		await screen.findByRole('button', { name: 'Mark as a mistake' });
		expect(sent.at(-1)).toMatchObject({
			method: 'DELETE',
			path: '/api/decisions/records/9010/review?question_key=parent'
		});
	});

	it('keeps what was typed when mike does not answer or no longer keeps the decision', async () => {
		await open('9010');
		await fireEvent.click(screen.getByRole('radio', { name: 'Right answer' }));
		await choose('The right answer', 'm2');
		await choose('Cause', 'wording');
		const typed = () => screen.getByRole<HTMLTextAreaElement>('textbox').value;
		await fireEvent.input(screen.getByRole('textbox'), { target: { value: 'Names the sender.' } });

		const given = answer;
		answer = () => {
			throw new TypeError('Failed to fetch');
		};
		await fireEvent.click(save());
		await screen.findByText(
			'mike did not answer, so the review may not be saved. Save it again in a moment.'
		);
		expect(typed()).toBe('Names the sender.');

		answer = () => ({ status: 500, body: '' });
		await fireEvent.click(save());
		await screen.findByText(
			'mike did not answer, so the review may not be saved. Save it again in a moment.'
		);
		expect(typed()).toBe('Names the sender.');

		answer = (path, method) => (method === 'GET' ? given(path, 'GET') : { status: 502, body: '' });
		await fireEvent.click(save());
		await screen.findByText('mike did not answer. The review is not saved.');
		expect(typed()).toBe('Names the sender.');

		answer = (path) =>
			path.includes('/records/')
				? { status: 404, body: { error: 'no decision 9010' } }
				: given(path, 'GET');
		await invalidateApiCache('/api/decisions');
		document.dispatchEvent(new Event('visibilitychange'));
		await screen.findByText('Decision 9010 is not kept');
		expect(screen.getByRole('heading', { level: 1 }).textContent).toContain('Decision 9010');
		expect(typed()).toBe('Names the sender.');
	});

	it('shows what mike stored when only its answer got lost', async () => {
		await open('9010');
		await fireEvent.click(screen.getByRole('radio', { name: 'Right answer' }));
		await choose('The right answer', 'm2');
		await choose('Cause', 'wording');
		const remedy = reviewFixture().remedy;
		await fireEvent.input(screen.getByRole('textbox'), { target: { value: remedy } });
		const given = answer;
		answer = (path, method) => {
			const done = given(path, method);
			if (method === 'GET') return done;
			throw new TypeError('Failed to fetch');
		};
		await fireEvent.click(save());
		await screen.findByRole('button', { name: 'Edit review' });
		expect(screen.queryByRole('alert')).toBeNull();

		await fireEvent.click(screen.getByRole('button', { name: 'Remove' }));
		await fireEvent.click(screen.getByRole('button', { name: 'Remove' }));
		await screen.findByRole('button', { name: 'Mark as a mistake' });
		expect(text()).not.toContain('mike did not answer');
	});

	it('opens on request, with the focus in its first field', async () => {
		await open('9007');
		await fireEvent.click(screen.getByRole('button', { name: 'Mark as a mistake' }));
		await waitFor(() =>
			expect(document.activeElement).toBe(screen.getByRole('combobox', { name: 'Question' }))
		);
		await fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
		expect(text()).not.toContain('never trains a model');
	});
});
