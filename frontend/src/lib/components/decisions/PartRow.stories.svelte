<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import Part from './Part.svelte';
	import PartRow from './PartRow.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/PartRow',
		component: PartRow,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const width = (name: string) =>
			canvas.getByRole('region', { name }).getBoundingClientRect().width;
		await expect(Math.round(width('Left') / width('Right'))).toBe(2);
	}}
>
	{#snippet template()}
		<div class="w-[640px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<PartRow columns="2fr 1fr">
					<Part title="Left"><p>Two thirds.</p></Part>
					<Part title="Right"><p>One third.</p></Part>
				</PartRow>
			</div>
		</div>
	{/snippet}
</Story>
