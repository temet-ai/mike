<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { recordFixture } from '$lib/decisions/__fixtures__/records';
	import RecordFacts from './RecordFacts.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/RecordFacts',
		component: RecordFacts,
		tags: ['autodocs']
	});

	/** As long as the longest facts mike sends. */
	const long = 'The reply names the port and asks for the page to be looked at next. '.repeat(620);
	const record = recordFixture({ facts: { ...recordFixture().facts, thread: long } });
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const facts = canvas.getByRole('group', { name: 'The facts' });
		await expect(facts.clientHeight).toBeLessThanOrEqual(640);
		await expect(facts.scrollHeight).toBeGreaterThan(640);
		await expect(facts.textContent!.length).toBeGreaterThan(42_000);
		await expect(canvas.getByText('m10')).toBeVisible();
		await expect(canvas.getAllByText(/I am here until five/)[0]).toHaveStyle(
			'white-space: pre-wrap'
		);
	}}
>
	{#snippet template()}
		<div class="w-[600px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<RecordFacts {record} />
			</div>
		</div>
	{/snippet}
</Story>
