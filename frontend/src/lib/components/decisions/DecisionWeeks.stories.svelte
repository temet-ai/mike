<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { resolve } from '$app/paths';
	import { splitCalibrationFixture } from '$lib/decisions/__fixtures__/calibration';
	import DecisionWeeks from './DecisionWeeks.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/DecisionWeeks',
		component: DecisionWeeks,
		tags: ['autodocs']
	});

	const report = splitCalibrationFixture();
	const weeks = report.weeks ?? [];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const table = canvas.getByRole('table', { name: 'Same answer as Claude, by week' });
		await expect(within(table).getAllByRole('columnheader')).toHaveLength(9);
		await expect(table.scrollWidth).toBeLessThanOrEqual(table.clientWidth + 1);
		const author = canvasElement.querySelector<HTMLElement>('tbody[data-point="change_author"]')!;
		await expect(
			within(author).getByTitle('Week of 9 November: the same answer as Claude 50 of 50 times')
		).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<DecisionWeeks
					{weeks}
					points={report.points}
					labels="claude"
					hrefOf={(point) => resolve('/decisions/[point]', { point })}
				/>
			</div>
		</div>
	{/snippet}
</Story>
