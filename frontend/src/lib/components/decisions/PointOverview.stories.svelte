<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import { calibrationFixture } from '$lib/decisions/__fixtures__/calibration';
	import { detailFixture, NOW } from '$lib/decisions/__fixtures__/points';
	import { heldFixture } from '$lib/decisions/__fixtures__/held';
	import { detailLines } from '$lib/decisions/weekly';
	import PointOverview from './PointOverview.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/PointOverview',
		component: PointOverview,
		tags: ['autodocs']
	});

	const report = calibrationFixture();
	const weeks = report.weeks ?? [];
	const row = report.points.find((point) => point.point === 'lesson_supply');
	const lines = row ? detailLines(row, weeks, report.lesson_holds ?? []) : [];
	const onMode = fn();
	/** Its model before is older than the window, so no row of the table gives its time. */
	const point = detailFixture('lesson_supply');
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(
			canvas.getByText('Is this lesson about the work the prompt asks for?')
		).toBeVisible();
		await userEvent.selectOptions(canvas.getByRole('combobox'), 'off');
		await expect(onMode).toHaveBeenCalledWith('off');
		await expect(canvas.getByRole('table', { name: 'Prompts answered in time' })).toBeVisible();
		await expect(canvas.getByText(/^Before: Jev/)).toBeVisible();
		await expect(canvas.getByRole('table', { name: 'By week' })).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<PointOverview {point} days={7} {weeks} {lines} now={NOW} held={heldFixture()} {onMode} />
			</div>
		</div>
	{/snippet}
</Story>
