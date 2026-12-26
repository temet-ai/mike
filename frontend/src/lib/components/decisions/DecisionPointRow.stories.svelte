<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { resolve } from '$app/paths';
	import { longNamedPoint, MODEL, NOW, pointFixture } from '$lib/decisions/__fixtures__/points';
	import DecisionPointRow from './DecisionPointRow.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/DecisionPointRow',
		component: DecisionPointRow,
		tags: ['autodocs']
	});

	const rows = [
		...[
			'turn_judge',
			'supply_verdict',
			'fleet_triage',
			'lesson_shape',
			'skill_trigger',
			'gate_blame'
		].map((point) => pointFixture(point)),
		longNamedPoint()
	];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByRole('row')).toHaveLength(rows.length);
		await expect(canvas.getByText('585 skipped')).toBeVisible();
		await expect(canvas.getByText('never asked')).toBeVisible();
		await expect(canvas.getByText('last 12 Dec')).toBeVisible();
		await expect(canvas.getByText(/differs by fleet/)).toBeVisible();
		const row = canvasElement.querySelector<HTMLElement>('tbody[data-point="turn_judge"]')!;
		const box = row.getBoundingClientRect();
		const hit = document.elementFromPoint(box.right - 20, box.top + box.height / 2);
		await expect(hit).toBe(within(row).getByRole('link', { name: 'Turn judge' }));
		for (const cell of canvas.getAllByRole('cell'))
			await expect(cell.scrollWidth).toBeLessThanOrEqual(cell.clientWidth + 1);
	}}
>
	{#snippet template()}
		<div class="w-[1138px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<table class="w-full table-fixed" aria-label="Rows">
					{#each rows as point (point.point)}
						<DecisionPointRow {point} href={resolve('/decisions')} usual={MODEL} now={NOW} />
					{/each}
				</table>
			</div>
		</div>
	{/snippet}
</Story>
