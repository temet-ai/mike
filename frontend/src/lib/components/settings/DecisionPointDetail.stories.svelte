<script module lang="ts">
	import type { ComponentProps } from 'svelte';
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import DecisionPointDetail from './DecisionPointDetail.svelte';
	import { calibrationFixture } from '$lib/decisions/__fixtures__/calibration';

	const onModeChange = fn();
	const calibration = calibrationFixture();
	const weeks = calibration.weeks ?? [];
	const row = calibration.points.find((point) => point.point === 'lesson_supply')!;
	const turnJudge = calibration.points.find((point) => point.point === 'turn_judge')!;

	const { Story } = defineMeta({
		title: 'Settings/DecisionPointDetail',
		component: DecisionPointDetail,
		tags: ['autodocs']
	});
</script>

{#snippet inTable(args: ComponentProps<typeof DecisionPointDetail>)}
	<!-- The table the row opens in gives it its columns. -->
	<div
		role="table"
		aria-label="Decision points"
		style:--dcp-cols="minmax(0, 1fr) repeat({weeks.length}, 5rem)"
	>
		<div role="rowgroup"><DecisionPointDetail {...args} /></div>
	</div>
{/snippet}

<Story
	name="Default"
	args={{
		row,
		weeks,
		holds: calibration.lesson_holds ?? [],
		windowDays: calibration.window_days,
		onModeChange
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const mode = canvas.getByRole('combobox', { name: 'Lesson supply floor mode' });
		await userEvent.selectOptions(mode, 'shadow');
		await expect(onModeChange).toHaveBeenCalledWith('lesson_supply', 'shadow');
		for (const line of canvasElement.querySelectorAll('[data-line] [role="row"]')) {
			await expect(line.querySelectorAll('[role="cell"]')).toHaveLength(weeks.length);
		}
	}}
>
	{#snippet template(args)}
		{@render inTable(args)}
	{/snippet}
</Story>

<Story
	name="Handed to a local model"
	args={{
		row: turnJudge,
		weeks,
		holds: calibration.lesson_holds ?? [],
		windowDays: calibration.window_days,
		onModeChange
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(
			canvas.getByText(/decided by the local model \(small-judge-1\) since/)
		).toBeVisible();
		await expect(canvas.getByRole('link', { name: 'The comparison' })).toHaveAttribute(
			'href',
			'https://example.com/comparison'
		);
	}}
>
	{#snippet template(args)}
		{@render inTable(args)}
	{/snippet}
</Story>
