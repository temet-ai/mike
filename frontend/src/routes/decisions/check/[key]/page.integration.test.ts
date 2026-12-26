// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	BlindWorld,
	checkFixture,
	closed,
	KEY,
	LEAKS,
	RECORD_ID,
	refusal,
	SECRET_FACT,
	SESSION,
	stored,
	takenBack,
	timesCheckFixture,
	unknown,
	waiting,
	type StateFixture
} from '$lib/components/blind-checks/__fixtures__/blindChecks';
import { formatInstant } from '$lib/decisions/format';
import { NOW } from '$lib/decisions/__fixtures__/points';
import { __resetApiCacheForTests, invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';
import { openAt, page } from '$lib/test-support/navigation.svelte';

vi.mock('$app/state', async () => await import('$lib/test-support/navigation.svelte'));
vi.mock('$app/navigation', async () => await import('$lib/test-support/navigation.svelte'));

import Page from './+page.svelte';

let world: BlindWorld;
let visibility: DocumentVisibilityState;
const spoken: unknown[] = [];

const text = () => document.body.textContent?.replace(/\s+/g, ' ') ?? '';
const reads = () => world.count('GET', '/state');

/** Lets the time of the page run on, with everything it asks for. */
async function pass(ms = 0): Promise<void> {
	await vi.advanceTimersByTimeAsync(ms);
	await tick();
}
async function see(state: DocumentVisibilityState): Promise<void> {
	visibility = state;
	document.dispatchEvent(new Event('visibilitychange'));
	await pass();
}
async function open(): Promise<void> {
	openAt(`/decisions/check/${KEY}`, { key: KEY });
	render(Page);
	await pass();
}

beforeEach(() => {
	__resetApiCacheForTests();
	vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout'], now: NOW });
	world = new BlindWorld();
	visibility = 'visible';
	Object.defineProperty(document, 'visibilityState', {
		configurable: true,
		get: () => visibility
	});
	vi.stubGlobal('fetch', world.fetch);
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
			disconnect() {}
		}
	);
	spoken.length = 0;
	for (const way of ['log', 'info', 'warn', 'error', 'debug'] as const)
		vi.spyOn(console, way).mockImplementation((...said) => void spoken.push(...said));
});
afterEach(async () => {
	cleanup();
	vi.useRealTimers();
	vi.restoreAllMocks();
	vi.unstubAllGlobals();
	Reflect.deleteProperty(document, 'visibilityState');
	await invalidateApiCache('');
});

describe('reading a check', () => {
	it('opens it once it can be seen, and never twice', async () => {
		visibility = 'hidden';
		await open();
		await pass(20_000);
		expect(world.calls).toEqual([]);
		await see('visible');
		expect(world.count('POST', '/open')).toBe(1);
		await see('hidden');
		await see('visible');
		expect(world.count('POST', '/open')).toBe(1);
	});

	it('asks every 5 seconds while a reply can come and the page is seen', async () => {
		await open();
		expect(reads()).toBe(1);
		await pass(5_000);
		world.state = { body: unknown('pasted') };
		await pass(5_000);
		expect(reads()).toBe(3);
		await pass(5_000);
		expect(reads()).toBe(4);
		await see('hidden');
		await pass(30_000);
		expect(reads()).toBe(4);
		await see('visible');
		expect(reads()).toBe(5);
	});

	it('sees a stored answer being taken back, asking less often and never while hidden', async () => {
		world.state = { body: stored() };
		await open();
		await pass(14_000);
		expect(reads()).toBe(1);
		world.state = { body: takenBack('answered_twice') };
		await pass(1_000);
		expect(reads()).toBe(2);
		expect(text()).toContain('Taken back');
		expect(text()).not.toContain('Stored: yes');
		await pass(60_000);
		expect(reads()).toBe(2);

		world.state = { body: stored() };
		await see('hidden');
		await pass(60_000);
		expect(reads()).toBe(2);
	});

	it.each([takenBack('answered_twice'), closed()])(
		'asks no more after $state, but once when the page is seen again',
		async (state) => {
			world.state = { body: state };
			await open();
			await pass(30_000);
			expect(reads()).toBe(1);
			await see('hidden');
			await see('visible');
			await pass(30_000);
			expect(reads()).toBe(2);
		}
	);

	it('keeps the facts while mike is away and finds the state by itself', async () => {
		await open();
		world.silent = true;
		await pass(5_000);
		expect(text()).toContain('Waiting for your reply');
		await pass(5_000);
		expect(text()).toContain('mike does not answer');
		expect(text()).toContain(SECRET_FACT);
		expect(text()).toContain('blind check 14: yes');
		world.silent = false;
		world.state = { body: stored() };
		await pass(5_000);
		expect(text()).toContain('Stored: yes');
	});

	it.each([
		[403, "mike did not accept this page's address", false],
		[404, 'No blind check has this address', false],
		[410, 'Could not open the blind check', false],
		[503, 'Blind checks cannot be opened now', true],
		[500, 'Could not open the blind check', true]
	])('says why it cannot be opened: %i', async (status, title, retry) => {
		world.check = refusal(status, 'A sentence of the server.');
		await open();
		expect(text()).toContain(title);
		expect(text()).toContain('A sentence of the server.');
		expect(screen.queryByRole('button', { name: 'Retry' }) !== null).toBe(retry);
		expect(document.title).toBe('Blind check — mike');
	});

	it('tells an old mike and a stopped one from a wrong address, and opens on Retry', async () => {
		world.check = refusal(404);
		world.open = refusal(404);
		await open();
		expect(text()).toContain('This mike has no blind checks');
		cleanup();
		world = new BlindWorld();
		world.silent = true;
		vi.stubGlobal('fetch', world.fetch);
		await open();
		expect(text()).toContain('mike does not answer.');
		world.silent = false;
		screen.getByRole('button', { name: 'Retry' }).click();
		await pass();
		expect(text()).toContain(SECRET_FACT);
	});

	it('shows the times in the question and the answers as local time, and the word as sent', async () => {
		const check = timesCheckFixture();
		world.check = { body: check };
		await open();
		const [first] = check.facts.earlier_messages as { queued_at: string }[];
		expect(text()).toContain(`queued at ${formatInstant(first?.queued_at)}, about the export.`);
		expect(text()).not.toMatch(/\d{4}-\d\d-\d\dT/);
		expect(
			[...document.querySelectorAll('.line__words')].map((line) => line.textContent?.trim())
		).toEqual(check.answers.map(({ answer }) => `blind check 14: ${answer}`));
		expect(text()).toContain('ledger');
	});

	it('works out the closing time and the name of the point when they are not sent', async () => {
		const { label, closes_at, ...rest } = checkFixture();
		world.check = { body: rest };
		await open();
		await pass();
		expect(text()).toContain(`${label}, decided`);
		const drawn = Date.parse(rest.drawn_at);
		expect(Date.parse(closes_at) - drawn).toBe(7 * 24 * 60 * 60_000);
		expect(text()).toMatch(/looks for the reply until \d+ Jan \d\d:\d\d\./);
	});
});

describe('what must not be seen', () => {
	const STATES: StateFixture[] = [
		waiting(),
		unknown('not_independent'),
		stored(),
		takenBack('left_out'),
		closed()
	];

	it.each(STATES)('shows no hint at the answer of mike while $state', async (state) => {
		const check = checkFixture();
		world.check = {
			body: {
				...check,
				...LEAKS,
				record_id: RECORD_ID,
				question: { ...check.question, ...LEAKS },
				session: { ...check.session, ...LEAKS },
				answers: check.answers.map((one) => ({ ...one, ...LEAKS }))
			}
		};
		world.state = { body: { ...state, ...LEAKS, record_id: RECORD_ID } };
		await open();
		expect(text()).toContain(SECRET_FACT);
		const seen = `${document.documentElement.outerHTML} ${document.title} ${page.url.href}`;
		for (const leak of Object.values(LEAKS)) expect(seen).not.toContain(String(leak));
		for (const field of ['probability', 'stratum', 'chance', 'is_uniform', 'agreed', 'compared'])
			expect(seen).not.toContain(field);
		expect(seen.includes(String(RECORD_ID))).toBe(state.state === 'stored');
		const ways = [...document.querySelectorAll('a')].map((link) => link.getAttribute('href'));
		const draw = `/decisions/check?point=prod_detect&session=${SESSION}`;
		expect(ways.filter((way) => way !== draw)).toEqual(
			state.state === 'stored' ? [`/decisions/prod_detect/${RECORD_ID}`] : []
		);
	});

	it('keeps the facts out of the URL, the title, storage, the cache and the console', async () => {
		const kept: string[] = [];
		vi.spyOn(Storage.prototype, 'setItem').mockImplementation((...pair) => void kept.push(...pair));
		const put = vi.spyOn(IDBObjectStore.prototype, 'put');
		const add = vi.spyOn(IDBObjectStore.prototype, 'add');
		await open();
		await pass(12_000);
		expect(text()).toContain(SECRET_FACT);
		const elsewhere = [
			page.url.href,
			document.title,
			...kept,
			...spoken.map(String),
			JSON.stringify([...put.mock.calls, ...add.mock.calls])
		].join(' ');
		expect(elsewhere).not.toContain('heron');
	});
});
