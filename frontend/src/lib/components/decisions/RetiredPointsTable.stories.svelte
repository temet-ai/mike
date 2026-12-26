<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { retiredFixture } from '$lib/decisions/__fixtures__/points';
	import RetiredPointsTable from './RetiredPointsTable.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/RetiredPointsTable',
		component: RetiredPointsTable,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByRole('row')).toHaveLength(13);
		await expect(canvas.getByText('verifier_precheck')).toBeVisible();
		await expect(canvas.queryAllByRole('link')).toHaveLength(0);
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<RetiredPointsTable points={retiredFixture().points} />
		</div>
	{/snippet}
</Story>
