<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect } from 'storybook/test';
	import TimeBar from './time-bar.svelte';

	const { Story } = defineMeta({
		title: 'UI/TimeBar',
		component: TimeBar,
		tags: ['autodocs']
	});

	const rows = [
		{ name: 'desk', p50: 600, p95: 1600 },
		{ name: 'laptop', p50: 200, p95: 400 },
		{ name: 'no calls', p50: null, p95: null }
	];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const bars = [...canvasElement.querySelectorAll('[data-slot="time-bar"]')];
		const part = (bar: Element, name: string) =>
			Math.round(
				(bar.querySelector(`[data-slot="time-bar-${name}"]`)!.getBoundingClientRect().width /
					bar.getBoundingClientRect().width) *
					1000
			);
		await expect(bars.map((bar) => part(bar, 'p50'))).toEqual([375, 125, 0]);
		await expect(bars.map((bar) => part(bar, 'p95'))).toEqual([1000, 250, 0]);
		for (const bar of bars) await expect(bar).toHaveAttribute('aria-hidden', 'true');
	}}
>
	{#snippet template()}
		<div class="w-[480px] bg-[var(--surface-card)] p-4 font-mono text-xs text-[var(--text-2)]">
			{#each rows as row (row.name)}
				<div class="grid grid-cols-[6rem_1fr_9rem] items-center gap-3 py-1">
					<span>{row.name}</span>
					<TimeBar p50={row.p50} p95={row.p95} max={1600} />
					<span>{row.p50 === null ? 'none' : `${row.p50} ms, 95% ${row.p95}`}</span>
				</div>
			{/each}
		</div>
	{/snippet}
</Story>
