<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { modelRunsFixture } from '$lib/decisions/__fixtures__/modelRuns';
	import { pointRuns } from '$lib/decisions/modelRuns';
	import PointTrainings from './PointTrainings.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/PointTrainings',
		component: PointTrainings,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByRole('table', { name: 'Trainings' })).toBeVisible();
		// Three questions with five trainings each, under one head.
		await expect(canvas.getAllByRole('row')).toHaveLength(16);
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<PointTrainings groups={pointRuns(modelRunsFixture(), 'turn_judge')} />
		</div>
	{/snippet}
</Story>
