<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { detailFixture, NOW } from '$lib/decisions/__fixtures__/points';
	import { modelRunsFixture } from '$lib/decisions/__fixtures__/modelRuns';
	import PointLearning from './PointLearning.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/PointLearning',
		component: PointLearning,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByRole('table', { name: 'Sources' })).toBeVisible();
		await expect(canvas.getByRole('table', { name: 'Trainings' })).toBeVisible();
		const examples = within(canvas.getByRole('table', { name: 'Examples' }));
		await expect(examples.getByText('only for testing')).toBeVisible();
		await expect(canvas.getByText('It fell behind for two days.')).toBeVisible();
		await expect(canvas.getAllByText('Reversed')).toHaveLength(1);
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<PointLearning point={detailFixture('turn_judge')} runs={modelRunsFixture()} now={NOW} />
			</div>
		</div>
	{/snippet}
</Story>
