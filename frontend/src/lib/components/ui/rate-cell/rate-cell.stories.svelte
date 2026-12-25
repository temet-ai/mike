<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect } from 'storybook/test';
	import RateCell from './rate-cell.svelte';

	const { Story } = defineMeta({
		title: 'UI/RateCell',
		component: RateCell,
		tags: ['autodocs'],
		parameters: {
			docs: {
				description: {
					component:
						'One rate in a table cell: the share that was right, the number of labels and a thin bar. Under 10 labels it shows the count and no percentage; under 30 it is muted. With nothing labelled the track is empty, and with nothing asked the cell is blank.'
				}
			}
		}
	});

	const cases = [
		{ name: '30 labels or more', right: 316, total: 336, asked: true, title: '316 of 336 right' },
		{ name: '10 to 29', right: 11, total: 16, asked: true, title: '11 of 16 right' },
		{ name: '1 to 9', right: 3, total: 4, asked: true, title: '3 of 4 right' },
		{ name: 'Calls, no label', right: 0, total: 0, asked: true, title: '816 calls, no labels' },
		{ name: 'No calls', right: 0, total: 0, asked: false, title: 'no calls' }
	];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const cells = Array.from(canvasElement.querySelectorAll('[data-slot="rate-cell"]'));
		const shown = cells.map((cell) =>
			Array.from(cell.querySelectorAll('.rate__value, .rate__total')).map((el) => el.textContent)
		);
		await expect(shown).toEqual([['94%', '336'], ['69%', '16'], ['3/4'], [], []]);
		await expect(cells.map((cell) => cell.querySelector('.rate__track') !== null)).toEqual([
			true,
			true,
			true,
			true,
			false
		]);
		await expect(cells[3]).toHaveAttribute('title', '816 calls, no labels');
		await expect(cells[3]?.textContent?.trim()).toBe('816 calls, no labels');
	}}
>
	{#snippet template()}
		<div class="rate-demo">
			{#each cases as { name, ...cell } (name)}
				<div class="rate-demo__row">
					<span class="rate-demo__name">{name}</span>
					<RateCell {...cell} />
				</div>
			{/each}
		</div>
	{/snippet}
</Story>

<style>
	.rate-demo {
		width: 20rem;
		background: var(--surface-card);
	}
	.rate-demo__row {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 4.5rem;
		align-items: center;
		border-bottom: var(--hairline) solid var(--border-subtle);
	}
	.rate-demo__name {
		padding-inline: var(--space-3);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
</style>
