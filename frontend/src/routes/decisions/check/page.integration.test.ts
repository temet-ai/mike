// @vitest-environment jsdom
import { cleanup, configure, fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
	BlindWorld,
	countsFixture,
	KEY,
	LEAKS,
	openChecksFixture,
	refusal,
	SESSION,
	sessionsFixture
} from '$lib/components/blind-checks/__fixtures__/blindChecks';
import { LONG_POINT } from '$lib/decisions/__fixtures__/points';
import { __resetApiCacheForTests, invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';
import { openAt, page } from '$lib/test-support/navigation.svelte';

vi.mock('$app/state', async () => await import('$lib/test-support/navigation.svelte'));
vi.mock('$app/navigation', async () => await import('$lib/test-support/navigation.svelte'));

import Page from './+page.svelte';

configure({ asyncUtilTimeout: 15_000 });

let world: BlindWorld;
const text = () => document.body.textContent?.replace(/\s+/g, ' ') ?? '';
const point = () => screen.getByRole<HTMLSelectElement>('combobox', { name: 'Point' });
const drawButton = () => screen.getByRole<HTMLButtonElement>('button', { name: 'Draw a check' });

async function open(search = ''): Promise<void> {
	openAt(`/decisions/check${search}`);
	render(Page);
	await waitFor(() => expect(document.querySelector('[data-slot="skeleton"]')).toBeNull());
}

beforeEach(() => {
	__resetApiCacheForTests();
	world = new BlindWorld();
	vi.stubGlobal('fetch', world.fetch);
});
afterEach(async () => {
	cleanup();
	vi.unstubAllGlobals();
	await invalidateApiCache('');
});

it('keeps both choices in the URL and draws one check on a double click', async () => {
	await open();
	await fireEvent.click(await screen.findByRole('radio', { name: /tidy the export script/ }));
	await waitFor(() => expect(point().disabled).toBe(false));
	await fireEvent.change(point(), { target: { value: 'prod_detect' } });
	await waitFor(() => expect(page.url.search).toBe(`?point=prod_detect&session=${SESSION}`));
	const button = drawButton();
	void fireEvent.click(button);
	void fireEvent.click(button);
	await waitFor(() => expect(page.url.pathname).toBe(`/decisions/check/${KEY}`));
	const draws = world.calls.filter((call) => call.method === 'POST');
	expect(draws.map((call) => call.body)).toEqual([{ point: 'prod_detect', session_id: SESSION }]);
});

it('chooses the only session there is, and nothing that is not on a list', async () => {
	world.sessions = { body: { sessions: sessionsFixture().filter((one) => one.id === SESSION) } };
	await open('?point=no_such_point&session=nobody');
	const only = await screen.findByRole<HTMLInputElement>('radio');
	expect(only.checked).toBe(true);
	await waitFor(() => expect(point().disabled).toBe(false));
	expect(point().value).toBe('');
	expect(drawButton().disabled).toBe(true);
});

it('offers the points a check can be drawn for, and all of them when mike does not say', async () => {
	await open();
	const options = () => [...point().options].map((option) => option.label || option.text.trim());
	await waitFor(() => expect(options()).toHaveLength(countsFixture().length + 1));
	expect(options()).toContain('Prod detection, 4 answered');
	expect(options()).toContain('Turn judge');
	cleanup();
	world.counts = refusal(500, 'no');
	await open();
	await waitFor(() => expect(options().length).toBeGreaterThan(20));
	expect(screen.queryByRole('alert')?.textContent?.trim()).toBe('');
	expect([...point().options].map((option) => option.value)).not.toContain(LONG_POINT);
});

it('shows no project for a session without one', async () => {
	const none = '(no project)';
	world.sessions = {
		body: { sessions: sessionsFixture().map((one) => ({ ...one, project: none })) }
	};
	world.open = {
		body: {
			checks: openChecksFixture().map((one) => ({
				...one,
				session: { ...one.session, project: none }
			}))
		}
	};
	await open();
	await screen.findByRole('link', { name: 'Blind check 14' });
	expect(text()).not.toContain(none);
	expect(screen.queryByRole('columnheader', { name: 'Project' })).toBeNull();
});

it('says what could not be loaded, in its place', async () => {
	for (const part of ['sessions', 'counts', 'points', 'open'] as const)
		world[part] = refusal(500, 'the database is away');
	await open();
	for (const title of [
		'Could not load the sessions',
		'Could not load the points',
		'Could not load the open checks'
	])
		await screen.findByText(title);
	cleanup();
	world = new BlindWorld();
	world.silent = true;
	vi.stubGlobal('fetch', world.fetch);
	await open();
	await screen.findByText('Could not load the sessions');
	expect(text()).toContain('mike does not answer.');
});

describe('a draw whose answer got lost', () => {
	const mine = (key: string) => ({
		...(openChecksFixture().find((one) => one.session.id === SESSION) as object),
		number: 15,
		key
	});
	const other = (key: string) => ({ ...mine(key), session: { id: 'another', name: 'another' } });
	const lost: [string, () => void][] = [
		['nothing came', () => (world.draw = refusal(502))],
		['the answer had no check in it', () => (world.draw = { body: {} })],
		['the answer could not be read', () => (world.draw = { body: null })]
	];
	async function drawWith(now: BlindWorld['open']): Promise<void> {
		await open(`?point=prod_detect&session=${SESSION}`);
		await screen.findByRole('link', { name: 'Blind check 14' });
		await waitFor(() => expect(drawButton().disabled).toBe(false));
		world.open = now;
		await fireEvent.click(drawButton());
	}

	it.each(lost)('goes to the new check when %s', async (_, lose) => {
		lose();
		const checks = [other('of-another'), mine('new-one'), ...openChecksFixture()];
		await drawWith({ body: { checks } });
		await waitFor(() => expect(page.url.pathname).toBe('/decisions/check/new-one'));
		expect(world.count('POST', '/blind-checks')).toBe(1);
	});

	it('says that none was drawn when only known checks and those of others are open', async () => {
		world.draw = refusal(502);
		await drawWith({ body: { checks: [other('of-another'), ...openChecksFixture()] } });
		await screen.findByText('mike did not answer. No check was drawn.');
		expect(page.url.pathname).toBe('/decisions/check');
		expect(point().value).toBe('prod_detect');
		expect(drawButton().disabled).toBe(false);
	});

	it('does not say that none was drawn when it cannot tell', async () => {
		const unsure =
			'mike did not answer, so a check may have been drawn. Look under Open checks before you draw another.';
		world.draw = refusal(502);
		await drawWith(refusal(502));
		await screen.findByText(unsure);
		// The list to look in is still there, under what went wrong.
		await screen.findByText('Could not load the open checks');
		screen.getByRole('link', { name: 'Blind check 14' });
		cleanup();

		// The list from before the draw was never read, so no check on it is known to be new.
		world.open = refusal(500, 'the database is away');
		await open(`?point=prod_detect&session=${SESSION}`);
		await screen.findByText('Could not load the open checks');
		await waitFor(() => expect(drawButton().disabled).toBe(false));
		world.open = { body: { checks: openChecksFixture() } };
		await fireEvent.click(drawButton());
		await screen.findByText(unsure);
	});
});

it('shows nothing that hints at the answers of mike, whatever the server sends', async () => {
	world.sessions = { body: { sessions: sessionsFixture().map((one) => ({ ...one, ...LEAKS })) } };
	world.counts = {
		body: { ...LEAKS, points: countsFixture().map((one) => ({ ...one, ...LEAKS })) }
	};
	world.open = {
		body: { checks: openChecksFixture().map((one) => ({ ...one, ...LEAKS, record_id: 990417 })) }
	};
	await open();
	await screen.findByRole('link', { name: 'Blind check 14' });
	await waitFor(() => expect(point().disabled).toBe(false));
	const html = document.documentElement.outerHTML;
	for (const leak of [...Object.values(LEAKS), 990417]) expect(html).not.toContain(String(leak));
});
