<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import RightOf from './RightOf.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/RightOf',
		component: RightOf,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('of 1,204')).toBeVisible();
		await expect(canvas.getByText('—')).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="flex gap-4 bg-[var(--surface-bg)] p-4 font-mono">
			<span><RightOf right={1012} cases={1204} /></span>
			<span><RightOf cases={12} /></span>
		</div>
	{/snippet}
</Story>
