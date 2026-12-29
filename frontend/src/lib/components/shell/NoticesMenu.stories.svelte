<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import type { MikeState } from '$lib/api/state';
	import {
		MIKE_STATE_MANY_NOTICES,
		MIKE_STATE_OK,
		MIKE_STATE_ONE_NOTICE
	} from '$lib/test-support/stateFixtures';
	import NoticesMenu from './NoticesMenu.svelte';

	const { Story } = defineMeta({
		title: 'Shell/NoticesMenu',
		component: NoticesMenu,
		tags: ['autodocs'],
		parameters: { layout: 'fullscreen' }
	});

	const body = within(document.body);
	const button = (canvasElement: HTMLElement, name: string | RegExp) =>
		within(canvasElement).findByRole('button', { name });

	async function openMenu(canvasElement: HTMLElement, name: string) {
		await userEvent.click(await button(canvasElement, name));
		const menu = await body.findByRole('dialog', { name: 'Notices' });
		await waitFor(() => expect(menu).toBeVisible());
		return within(menu);
	}

	let reads = 0;
	const firstRead = () => {
		reads = 0;
	};

	/** Answers once, then fails, as when mike stops. */
	const onceThenFails = async (): Promise<MikeState> => {
		reads += 1;
		if (reads > 1) throw new Error('mike did not answer');
		return MIKE_STATE_ONE_NOTICE;
	};

	/** Eight notices, then none, as after a fix. */
	const manyThenNone = async (): Promise<MikeState> => {
		reads += 1;
		return reads > 1 ? MIKE_STATE_OK : MIKE_STATE_MANY_NOTICES;
	};
</script>

{#snippet bar(args: {
	load?: () => Promise<Pick<MikeState, 'alerts' | 'notices'>>;
	pollMs?: number;
})}
	<div class="flex min-h-[640px] items-start justify-end p-4"><NoticesMenu {...args} /></div>
{/snippet}

<Story
	name="None"
	args={{ load: async () => MIKE_STATE_OK }}
	template={bar}
	play={async ({ canvasElement }) => {
		const menu = await openMenu(canvasElement, 'Notices: 0');
		await expect(menu.getByText('No notices.')).toBeVisible();
		await expect(menu.queryAllByRole('link')).toHaveLength(0);
	}}
/>

<Story
	name="One"
	args={{ load: async () => MIKE_STATE_ONE_NOTICE }}
	template={bar}
	play={async ({ canvasElement }) => {
		const menu = await openMenu(canvasElement, 'Notices: 1');
		await expect(menu.getByText('Job keeps failing')).toBeVisible();
		// The fact that is not known is neither listed nor counted.
		await expect(menu.queryByText('Config listener')).not.toBeInTheDocument();
		await expect(menu.getByText(/since 22:33 SAST, 5 Dec\. It ended with an alarm/)).toBeVisible();
		await expect(menu.getByRole('link', { name: 'Open the job' })).toHaveAttribute(
			'href',
			expect.stringMatching(/\/machines#failing-job-.*-learning_promote$/)
		);
		await expect(menu.queryByRole('button', { name: /dismiss/i })).not.toBeInTheDocument();
	}}
/>

<Story
	name="Many"
	args={{ load: async () => MIKE_STATE_MANY_NOTICES }}
	template={bar}
	play={async ({ canvasElement }) => {
		const menu = await openMenu(canvasElement, 'Notices: 8');
		const rows = [...document.querySelectorAll<HTMLElement>('[data-slot="notice"]')];
		await expect(rows.map((row) => row.dataset.notice)).toEqual([
			'llm_credit',
			'semantic_recall',
			'job_failing',
			'worker_failing',
			'link',
			'link',
			'worker_role',
			'side_calls'
		]);
		for (const row of rows) await expect(within(row).getAllByRole('link')).toHaveLength(1);
		await expect(menu.getByRole('heading', { name: 'Affects sessions' })).toBeVisible();
	}}
/>

<Story
	name="Unread"
	beforeEach={firstRead}
	args={{ load: onceThenFails, pollMs: 400 }}
	template={bar}
	play={async ({ canvasElement }) => {
		const menu = await openMenu(canvasElement, 'Notices: 1');
		await waitFor(() =>
			expect(menu.getByRole('status')).toHaveTextContent(
				/^Could not be read\. Last read at \d\d:\d\d SAST/
			)
		);
		await expect(menu.getByText('Job keeps failing')).toBeVisible();
		await expect(await button(canvasElement, 'Notices: 1')).toBeInTheDocument();
	}}
/>

<Story
	name="Link clicked"
	beforeEach={firstRead}
	args={{ load: manyThenNone, pollMs: 800 }}
	template={bar}
	play={async ({ canvasElement }) => {
		const trigger = await button(canvasElement, 'Notices: 8');
		const width = trigger.getBoundingClientRect().width;
		const menu = await openMenu(canvasElement, 'Notices: 8');
		const link = menu.getByRole('link', { name: 'Open the worker' });
		// Stay on the story: the address is what is checked, not the page behind it.
		link.addEventListener('click', (event) => event.preventDefault());
		// A poll that finds nothing wrong leaves the open list alone.
		await new Promise((done) => setTimeout(done, 1_000));
		await expect(document.querySelectorAll('[data-slot="notice"]')).toHaveLength(8);
		await userEvent.click(link);
		await waitFor(() =>
			expect(body.queryByRole('dialog', { name: 'Notices' })).not.toBeInTheDocument()
		);
		const after = await button(canvasElement, 'Notices: 0');
		await expect(after.getBoundingClientRect().width).toBe(width);
	}}
/>
