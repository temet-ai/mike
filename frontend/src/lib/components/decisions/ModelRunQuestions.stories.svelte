<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { modelRunsFixture } from '$lib/decisions/__fixtures__/modelRuns';
	import ModelRunQuestions from './ModelRunQuestions.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/ModelRunQuestions',
		component: ModelRunQuestions,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const heads = canvas.getAllByRole('rowheader').map((head) => head.textContent?.trim());
		await expect(heads[0]).toMatch(/^Got worse/);
		await expect(canvas.getAllByRole('row')).toHaveLength(1 + heads.length + 16);
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<ModelRunQuestions
				questions={modelRunsFixture()[0]?.questions ?? []}
				labelOf={(point) => point}
				label="Scores of the training"
			/>
		</div>
	{/snippet}
</Story>
