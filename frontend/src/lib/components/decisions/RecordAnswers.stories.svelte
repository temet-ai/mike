<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { recordFixture } from '$lib/decisions/__fixtures__/records';
	import RecordAnswers from './RecordAnswers.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/RecordAnswers',
		component: RecordAnswers,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const options = [...canvasElement.querySelectorAll('[data-option]')].map((option) =>
			option.getAttribute('data-option')
		);
		await expect(options).toEqual(['m1', 'm10', 'm2', 'm3']);
		await expect(canvas.getByText('left out by the time limit of two days')).toBeVisible();
		const chosen = canvasElement.querySelector('[data-chosen]');
		await expect(chosen).toHaveTextContent('m3, chosen');
	}}
>
	{#snippet template()}
		<div class="w-[600px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<RecordAnswers record={recordFixture()} />
			</div>
		</div>
	{/snippet}
</Story>
