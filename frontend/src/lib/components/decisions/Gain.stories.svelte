<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import Gain from './Gain.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/Gain',
		component: Gain,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('+14')).toBeVisible();
		await expect(canvas.getByText('−3')).toHaveAttribute('data-tone', 'worse');
	}}
>
	{#snippet template()}
		<div class="flex gap-4 bg-[var(--surface-bg)] p-4 font-mono">
			<Gain gain={14} /><Gain gain={-3} /><Gain gain={0} /><Gain gain={null} />
		</div>
	{/snippet}
</Story>
