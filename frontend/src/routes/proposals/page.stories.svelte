<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import ProposalsPage from './+page.svelte';
	import {
		HARBOUR,
		LAPTOP,
		PROJECT_KEY_RE,
		stubKeyedProjects,
		withKeys
	} from '$lib/test-support/keyedProjects';
	import type { ProposalsPageData } from './+page';
	import {
		PROJECT_PROPOSALS,
		PROPOSAL_PROJECT_UUID,
		PROPOSAL_PROJECTS
	} from '$lib/test-support/proposalsFixtures';
	import { stubFetchJsonRouter, typed, type TypedBody } from '$lib/test-support/storyFetchStubs';

	const DATA: ProposalsPageData = {
		projects: PROPOSAL_PROJECTS.projects,
		projectsError: null,
		selected: PROPOSAL_PROJECT_UUID,
		proposals: PROJECT_PROPOSALS,
		proposalsError: null,
		order: 'default'
	};

	const SUGGESTED: ProposalsPageData = {
		...DATA,
		order: 'suggested',
		proposals: { ...PROJECT_PROPOSALS, suggested_accept: { '1303': 0.62 } }
	};

	let decision: { url: string; body: unknown } | null = null;

	function router(method: string, url: string, body: unknown): TypedBody {
		if (method === 'POST' && url.includes('/decision')) {
			decision = { url, body };
			return typed<{ ok: boolean }>({ ok: true });
		}
		if (url.includes('/api/proposals/projects')) {
			return typed<typeof PROPOSAL_PROJECTS>(PROPOSAL_PROJECTS);
		}
		return typed<typeof PROJECT_PROPOSALS>(PROJECT_PROPOSALS);
	}

	const KEY_OF_FOLDER = {
		'/Users/sam/code/storefront': HARBOUR,
		'/Users/sam/code/billing-service': LAPTOP
	};

	const { Story } = defineMeta({
		title: 'Routes/Proposals',
		component: ProposalsPage,
		tags: ['autodocs'],
		parameters: { layout: 'fullscreen' },
		argTypes: { data: { control: false } }
	});
</script>

<Story
	name="Default"
	loaders={[
		async () => {
			decision = null;
			stubFetchJsonRouter(router);
			return {};
		}
	]}
	args={{ data: DATA }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByRole('heading', { level: 1, name: 'Proposals' })).toBeInTheDocument();
		const tab = canvas.getByRole('tab', { name: /storefront/ });
		await expect(tab).toHaveTextContent('3 proposals, 2 waiting on you');
		await expect(canvas.getByRole('heading', { level: 2, name: 'storefront' })).toBeInTheDocument();
		await expect(canvas.getByText('.claude/rules/dependency-pins.md')).toBeInTheDocument();
		const first = within(canvas.getByRole('group', { name: 'Your decision on lesson 1303' }));
		await userEvent.click(first.getByRole('button', { name: 'Decline' }));
		await waitFor(() =>
			expect(decision).toEqual({
				url: '/api/proposals/1303/decision',
				body: { decision: 'decline' }
			})
		);
		await waitFor(() =>
			expect(canvas.getByRole('status')).toHaveTextContent('Lesson 1303: Declined.')
		);

		await userEvent.click(
			within(
				canvasElement.querySelectorAll<HTMLElement>('[data-slot="proposal-row"]')[2]!
			).getByRole('button', { name: 'not for this file' })
		);
		await waitFor(() =>
			expect(decision).toEqual({
				url: '/api/proposals/1320/decision',
				body: { decision: 'decline', reason: 'wrong_home' }
			})
		);
		await waitFor(() =>
			expect(canvas.getByRole('status')).toHaveTextContent(
				'Lesson 1320: Declined because it is not for this file.'
			)
		);
	}}
/>

<Story
	name="Suggested order"
	loaders={[
		async () => {
			decision = null;
			stubFetchJsonRouter(router);
			return {};
		}
	]}
	args={{ data: SUGGESTED }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByLabelText('Order')).toHaveValue('suggested');
		const chances = [...canvasElement.querySelectorAll<HTMLElement>('[data-slot="accept-chance"]')];
		await expect(chances.map((c) => c.textContent?.replace(/\s+/g, ' ').trim())).toEqual([
			'accept 62%',
			'accept —',
			'accept —'
		]);
		await expect(
			new Set(chances.map((c) => Math.round(c.getBoundingClientRect().width))).size
		).toBe(1);
		await expect(decision).toBeNull();
	}}
/>

<Story
	name="Projects without a folder"
	loaders={[
		async () => {
			stubFetchJsonRouter(router);
			stubKeyedProjects(KEY_OF_FOLDER);
			return {};
		}
	]}
	args={{ data: withKeys(DATA, KEY_OF_FOLDER) }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(await canvas.findByRole('tab', { name: /laptop/ })).toBeInTheDocument();
		await expect(
			await canvas.findByRole('heading', { level: 2, name: 'harbour' })
		).toBeInTheDocument();
		await expect(canvasElement.textContent).toContain('/srv/harbour on lighthouse');
		await expect(canvasElement.textContent).not.toMatch(PROJECT_KEY_RE);
	}}
/>
