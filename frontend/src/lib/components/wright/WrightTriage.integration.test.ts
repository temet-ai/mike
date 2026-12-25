// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { installWrightFetch, normalScenario } from '../__fixtures__/wright';

vi.mock('$app/navigation', () => ({ replaceState: vi.fn() }));
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));

import WrightPage from '../../../routes/wright/+page.svelte';
import { TRIAGE_VIEW_KEY } from './WrightTriage.svelte';

const realFetch = globalThis.fetch;

async function selectedView(): Promise<string | null> {
	const area = await screen.findByRole('tab', { name: 'By area' });
	const ranked = screen.getByRole('tab', { name: 'Ranked' });
	return (
		[ranked, area].find((t) => t.getAttribute('aria-selected') === 'true')?.textContent ?? null
	);
}

beforeEach(() => {
	localStorage.clear();
	installWrightFetch(normalScenario());
});

afterEach(() => {
	cleanup();
	localStorage.clear();
	globalThis.fetch = realFetch;
});

describe('the view of the triage queue on /wright', () => {
	it('opens on By area when that was chosen last', async () => {
		localStorage.setItem(TRIAGE_VIEW_KEY, 'area');
		render(WrightPage);

		expect(await selectedView()).toBe('By area');
	});

	it('keeps the view chosen on the page for the next visit', async () => {
		render(WrightPage);
		expect(await selectedView()).toBe('Ranked');

		await fireEvent.click(screen.getByRole('tab', { name: 'By area' }));
		cleanup();
		render(WrightPage);

		expect(await selectedView()).toBe('By area');
	});

	it('opens on Ranked when the saved value is not a view', async () => {
		localStorage.setItem(TRIAGE_VIEW_KEY, 'something else');
		render(WrightPage);

		expect(await selectedView()).toBe('Ranked');
	});
});
