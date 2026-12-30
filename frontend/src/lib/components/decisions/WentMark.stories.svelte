<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import WentMark from './WentMark.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/WentMark',
		component: WentMark,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		for (const word of ['Put in use', 'Failed', 'Not put in use'])
			await expect(canvas.getByText(word)).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="flex gap-4 bg-[var(--surface-bg)] p-4">
			<WentMark went="live" /><WentMark went="failed" /><WentMark went="kept" />
		</div>
	{/snippet}
</Story>
