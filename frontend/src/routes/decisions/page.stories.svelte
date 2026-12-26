<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { tick } from 'svelte';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import { page } from '$app/state';
	import { decisionsAnswer, type Answer } from '$lib/decisions/__fixtures__/api';
	import { pointsFixture } from '$lib/decisions/__fixtures__/points';
	import { invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';
	import Page from './+page.svelte';

	const { Story } = defineMeta({
		title: 'Routes/Decisions',
		component: Page,
		tags: ['autodocs'],
		parameters: { layout: 'fullscreen' }
	});

	let answer: (path: string) => Answer | null = decisionsAnswer;
	/** Counts up to draw the page anew, as a reload does. */
	let visit = $state(0);

	async function open(search: string): Promise<void> {
		await invalidateApiCache('');
		Object.assign(page, {
			url: new URL(`http://localhost/decisions${search}`),
			params: {}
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
					url: new URL('http://localhost/decisions'),
					params: {}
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
		const rows = () => canvasElement.querySelectorAll('tbody[data-point]');

		// Every point that mike asks stands in the list and leads to its own page.
		await waitFor(() => expect(rows()).toHaveLength(pointsFixture().points.length));
		await expect(canvas.getByRole('link', { name: 'Mail reply linkage' })).toHaveAttribute(
			'href',
			'/decisions/mail_reply_link'
		);
		await expect(canvas.queryByText('verifier_precheck')).toBeNull();

		// A search leaves the points it names, and one without a hit says so.
		await open('?q=mail_reply_link');
		await waitFor(() => expect(rows()).toHaveLength(1));
		await open('?q=nothing_like_it');
		await waitFor(() => expect(canvas.queryByText('Loading decisions')).toBeNull());
		await expect(rows()).toHaveLength(0);

		await open('?view=weeks');
		await expect(await canvas.findByRole('heading', { level: 2, name: /by week$/ })).toBeVisible();

		await open('?view=retired');
		await expect(await canvas.findByText('verifier_precheck')).toBeVisible();

		// A failed read gives mike's reason and can be tried again.
		answer = () => ({ status: 500, body: { error: 'the database is starting' } });
		await open('');
		await expect(await canvas.findByText('Could not load the decision points')).toBeVisible();
		await expect(canvas.getByText('the database is starting')).toBeVisible();
		answer = decisionsAnswer;
		await userEvent.click(canvas.getByRole('button', { name: 'Retry' }));
		await waitFor(() => expect(rows()).toHaveLength(pointsFixture().points.length));
	}}
>
	{#snippet template()}
		{#key visit}<Page />{/key}
	{/snippet}
</Story>
