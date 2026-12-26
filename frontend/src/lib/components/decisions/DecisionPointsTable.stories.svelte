<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import { resolve } from '$app/paths';
	import type { PointState } from '$lib/api/decisions';
	import { arrange, isSortKey, nextSort, type Sort } from '$lib/decisions/list';
	import { NOW, pointsFixture } from '$lib/decisions/__fixtures__/points';
	import DecisionPointsTable from './DecisionPointsTable.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/DecisionPointsTable',
		component: DecisionPointsTable,
		tags: ['autodocs']
	});

	const report = pointsFixture();
	const onClear = fn();
	let state = $state<PointState | null>(null);
	let sort = $state<Sort | null>(null);
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		state = null;
		sort = null;
		const ids = () =>
			[...canvasElement.querySelectorAll('tbody[data-point]')].map((row) =>
				row.getAttribute('data-point')
			);
		await expect(ids()).toHaveLength(41);
		await expect(canvas.getAllByRole('rowheader')).toHaveLength(6);
		const heads = canvas.getAllByRole('columnheader');
		await expect(heads.map((head) => Math.round(head.getBoundingClientRect().width))).toEqual([
			318, 104, 100, 84, 92, 96, 100, 144, 100
		]);
		await userEvent.click(canvas.getByRole('button', { name: 'Time' }));
		await expect(ids()[0]).toBe('supply_verdict');
		await userEvent.click(canvas.getByRole('button', { name: 'Area order' }));
		await expect(ids()[0]).toBe('prod_detect');
		await userEvent.click(canvas.getByRole('button', { name: 'Inactive 4' }));
		await expect(ids()).toHaveLength(4);
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<DecisionPointsTable
				points={report.points}
				shown={arrange(report.points, { state, query: '', sort })}
				states={report.states}
				{state}
				{sort}
				now={NOW}
				hrefOf={(point) => resolve('/decisions/[point]', { point })}
				onState={(value) => (state = value)}
				onSort={(key) => {
					if (isSortKey(key)) sort = nextSort(sort, key);
				}}
				onAreaOrder={() => (sort = null)}
				{onClear}
			/>
		</div>
	{/snippet}
</Story>
