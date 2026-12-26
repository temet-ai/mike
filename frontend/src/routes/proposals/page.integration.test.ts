// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Proposal, ProposalDecision } from '$lib/api/proposals';
import {
	PROJECT_PROPOSALS,
	PROPOSAL_NEW_RULE,
	PROPOSAL_PROJECTS
} from '$lib/test-support/proposalsFixtures';

const navigation = vi.hoisted(() => ({ goto: vi.fn(), invalidateAll: vi.fn() }));
vi.mock('$app/navigation', () => navigation);
vi.mock('$app/paths', () => ({ resolve: (path: string) => path }));

import Page from './+page.svelte';
import { load, type ProposalsPageData } from './+page';

const ID = PROPOSAL_NEW_RULE.lesson_id;

/** How lesson 1303 is decided when it is read; null while it waits, 'gone' when nothing answers. */
let stored: ProposalDecision | 'gone' | null = null;

async function answer(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
	if (init?.method === 'POST' || stored === 'gone') throw new TypeError('Failed to fetch');
	if (String(input).endsWith('/projects')) return Response.json(PROPOSAL_PROJECTS);
	const decision = stored;
	const now = (p: Proposal): Proposal => (p.lesson_id === ID ? { ...p, decision } : p);
	return Response.json({ ...PROJECT_PROPOSALS, proposals: PROJECT_PROPOSALS.proposals.map(now) });
}

async function read(): Promise<ProposalsPageData> {
	const url = new URL('http://localhost/proposals');
	return (await load({ url } as Parameters<typeof load>[0])) as ProposalsPageData;
}

/** Opens the page and declines lesson 1303 with a reason; its reply gets lost. */
async function declineAs(becomes: typeof stored) {
	const { rerender } = render(Page, { data: await read() });
	navigation.invalidateAll.mockImplementation(async () => rerender({ data: await read() }));
	const row = screen
		.getByRole('group', { name: `Your decision on lesson ${ID}` })
		.closest('article')!;
	stored = becomes;
	await fireEvent.click(within(row).getByRole('button', { name: 'not for this file' }));
	return within(row);
}

beforeEach(() => {
	stored = null;
	navigation.invalidateAll.mockReset();
	vi.stubGlobal('fetch', vi.fn(answer));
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

describe('a proposal whose reply got lost', () => {
	it.each([
		['declined', 'Declined', 'Declined because it is not for this file.'],
		['accepted', 'Accepted', 'Accepted. mike does not write rule or agent files yet']
	] as const)('is shown as it was stored: %s', async (becomes, badge, outcome) => {
		const row = await declineAs(becomes);

		expect(await row.findByText(badge)).toBeTruthy();
		await waitFor(() =>
			expect(screen.getByRole('status').textContent).toContain(`Lesson ${ID}: ${outcome}`)
		);
		expect(row.queryByRole('alert')).toBeNull();
		await waitFor(() =>
			expect(document.activeElement).toBe(row.getByRole('button', { name: 'Decline' }))
		);
	});

	it.each([null, 'gone'] as const)(
		'keeps the sentence and the list when a second look says %s',
		async (becomes) => {
			const row = await declineAs(becomes);

			expect((await row.findByRole('alert')).textContent).toBe(
				'mike did not answer, so this may not have been saved.'
			);
			expect(row.getByText('Waiting on you')).toBeTruthy();
			expect(navigation.invalidateAll).not.toHaveBeenCalled();
		}
	);
});
