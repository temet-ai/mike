<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect } from 'storybook/test';
	import Skeleton from './skeleton.svelte';

	const { Story } = defineMeta({
		title: 'UI/Skeleton',
		component: Skeleton,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const bars = Array.from(canvasElement.querySelectorAll<HTMLElement>('[data-slot="skeleton"]'));
		await expect(bars).toHaveLength(3);
		for (const bar of bars) {
			await expect(bar).toHaveAttribute('aria-hidden', 'true');
			await expect(bar).toHaveAttribute('data-motion', 'wait');
		}
		await expect(bars[1]!.offsetWidth).toBeLessThan(bars[0]!.offsetWidth);
		await expect(bars[2]!.offsetHeight).toBeGreaterThan(bars[0]!.offsetHeight);
	}}
>
	{#snippet template()}
		<div class="flex w-96 flex-col gap-3">
			<Skeleton />
			<Skeleton class="w-3/4" />
			<Skeleton class="h-6 w-12" />
		</div>
	{/snippet}
</Story>
