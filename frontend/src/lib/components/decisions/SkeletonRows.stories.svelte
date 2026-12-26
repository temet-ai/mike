<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';

	import SkeletonRows from './SkeletonRows.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/SkeletonRows',
		component: SkeletonRows,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.queryAllByRole('row')).toHaveLength(0);
		const rows = [...canvasElement.querySelectorAll('td')];
		await expect(rows).toHaveLength(6);
		await expect(rows[0]?.getBoundingClientRect().height).toBe(74);
	}}
>
	{#snippet template()}
		<div class="w-[600px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<table class="w-full" aria-label="Loading"><SkeletonRows columns={1} height={74} /></table>
			</div>
		</div>
	{/snippet}
</Story>
