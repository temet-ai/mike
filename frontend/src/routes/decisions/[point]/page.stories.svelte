<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { tick } from 'svelte';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import { page } from '$app/state';
	import { decisionsAnswer, type Answer } from '$lib/decisions/__fixtures__/api';
	import { invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';
	import Page from './+page.svelte';

	const { Story } = defineMeta({
		title: 'Routes/Decision point',
		component: Page,
		tags: ['autodocs'],
		parameters: { layout: 'fullscreen' }
	});

	let answer: (path: string) => Answer | null = decisionsAnswer;
	/** Counts up to draw the page anew, as a reload does. */
	let visit = $state(0);

	async function open(point: string, search = ''): Promise<void> {
		await invalidateApiCache('');
		Object.assign(page, {
			url: new URL(`http://localhost/decisions/${point}${search}`),
			params: { point }
		});
		visit += 1;
		await tick();
	}
</script>

<Story
	name="Default"
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL('http://localhost/decisions/turn_judge'),
					params: { point: 'turn_judge' }
				}
			}
		}
	}}
	loaders={[
		async () => {
			answer = decisionsAnswer;
			globalThis.fetch = async (input) => {
				const { status = 200, body } = answer(String(input)) ?? { status: 404, body: {} };
				return new Response(JSON.stringify(body), { status });
			};
			await invalidateApiCache('');
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		// What the point decides, and what its answers were used for.
		await expect(
			await canvas.findByRole('table', { name: 'What was done with the answers' })
		).toBeVisible();
		await expect(canvas.getByRole('tab', { name: 'Overview' })).toHaveAttribute(
			'aria-selected',
			'true'
		);

		// Each decision in the list leads to its own page.
		await open('mail_reply_link', '?tab=decisions');
		const table = await canvas.findByRole('table', { name: 'Decisions' });
		await waitFor(() =>
			expect(table.querySelector('a[href="/decisions/mail_reply_link/9010"]')).toBeVisible()
		);
		await userEvent.click(canvas.getByRole('button', { name: 'Load more' }));
		await waitFor(() => expect(canvas.queryByRole('button', { name: 'Load more' })).toBeNull());

		for (const tab of ['evidence', 'learning', 'questions']) {
			await open('turn_judge', `?tab=${tab}`);
			await waitFor(() => expect(canvasElement.querySelector('[data-slot="skeleton"]')).toBeNull());
			await expect(canvas.getByRole('tab', { selected: true })).toHaveTextContent(
				new RegExp(tab, 'i')
			);
		}

		// A retired point and a name that mike does not know are told apart.
		await open('verifier_precheck');
		await expect(await canvas.findByText('verifier_precheck is retired')).toBeVisible();
		await open('nothing_like_it');
		await expect(
			await canvas.findByText('No decision point is called nothing_like_it')
		).toBeVisible();

		await open('turn_judge');
		await expect(
			await canvas.findByRole('table', { name: 'What was done with the answers' })
		).toBeVisible();
	}}
>
	{#snippet template()}
		{#key visit}<Page />{/key}
	{/snippet}
</Story>
