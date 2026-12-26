<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { tick } from 'svelte';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import { page } from '$app/state';
	import { decisionsAnswer, type Answer } from '$lib/decisions/__fixtures__/api';
	import { invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';
	import Page from './+page.svelte';

	const { Story } = defineMeta({
		title: 'Routes/Decision',
		component: Page,
		tags: ['autodocs'],
		parameters: { layout: 'fullscreen' }
	});

	let answer: (path: string) => Answer | null = decisionsAnswer;
	/** Counts up to draw the page anew, as a reload does. */
	let visit = $state(0);

	async function open(record: string): Promise<void> {
		await invalidateApiCache('');
		Object.assign(page, {
			url: new URL(`http://localhost/decisions/mail_reply_link/${record}`),
			params: { point: 'mail_reply_link', record }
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
					url: new URL('http://localhost/decisions/mail_reply_link/9010'),
					params: { point: 'mail_reply_link', record: '9010' }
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
		const options = () =>
			[...canvasElement.querySelectorAll('[data-option]')].map((o) =>
				o.getAttribute('data-option')
			);

		// One question: what could be answered, what was chosen, and what later proved it wrong.
		await expect(
			await canvas.findByText('Which earlier message does this reply answer?')
		).toBeVisible();
		await expect(options()).toEqual(['m1', 'm10', 'm2', 'm3']);
		await expect(canvasElement.querySelector('[data-chosen]')).toHaveTextContent('m3');
		await expect(canvasElement).toHaveTextContent('Proven wrong. Right answer: m2');

		// Several questions stand in a table, and a review opens with the focus in its first field.
		await open('9007');
		await waitFor(() => expect(canvasElement.querySelectorAll('[data-question]')).toHaveLength(3));
		await userEvent.click(canvas.getByRole('button', { name: 'Mark as a mistake' }));
		await waitFor(() => expect(canvas.getByRole('combobox', { name: 'Question' })).toHaveFocus());
		await userEvent.click(canvas.getByRole('button', { name: 'Cancel' }));
		await expect(canvas.queryByRole('combobox', { name: 'Question' })).toBeNull();

		// No answer came in time.
		await open('9006');
		await waitFor(() => expect(canvasElement).toHaveTextContent('No answer: Timed out.'));

		// A decision that mike no longer has.
		await open('1');
		await expect(await canvas.findByText('Decision 1 is not kept')).toBeVisible();

		await open('9010');
		await expect(
			await canvas.findByText('Which earlier message does this reply answer?')
		).toBeVisible();
	}}
>
	{#snippet template()}
		{#key visit}<Page />{/key}
	{/snippet}
</Story>
