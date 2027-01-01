<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, within } from 'storybook/test';
	import {
		failedRunFixture,
		modelRunsFixture,
		smallRunFixture
	} from '$lib/decisions/__fixtures__/modelRuns';
	import { pointsFixture } from '$lib/decisions/__fixtures__/points';
	import ModelRuns from './ModelRuns.svelte';

	const labels = new Map(pointsFixture().points.map((point) => [point.point, point.label]));

	const { Story } = defineMeta({
		title: 'Decisions/ModelRuns',
		component: ModelRuns,
		tags: ['autodocs'],
		args: { runs: modelRunsFixture() },
		render: template
	});
</script>

{#snippet template(args: {
	runs: ReturnType<typeof modelRunsFixture> | null;
	current?: string | null;
})}
	<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
		<ModelRuns runs={args.runs} current={args.current} {labels} />
	</div>
{/snippet}

<Story
	name="Several trainings"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('mike-decisions-20261225', { selector: 'p' })).toBeVisible();
		const table = canvas.getByRole('table', { name: 'Trainings' });
		const [first] = within(table).getAllByRole('button', { expanded: false });
		if (!first) throw new Error('no training to open');
		await userEvent.click(first);
		await expect(first).toHaveAttribute('aria-expanded', 'true');
		await expect(canvas.getByRole('rowheader', { name: /^Got worse/ })).toBeVisible();
		await userEvent.click(canvas.getByRole('button', { name: 'Older trainings (1)' }));
		await expect(canvas.queryByRole('button', { name: /Older/ })).toBeNull();
	}}
/>

<Story
	name="Both models"
	args={{ runs: [smallRunFixture(), ...modelRunsFixture()] }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('reader-202612262005', { selector: 'p' })).toBeVisible();
		await expect(canvas.queryByText('The model before it')).toBeNull();
		await expect(canvas.getByText('+ 3,000 from mike-decisions')).toBeVisible();
		await expect(canvas.queryByText(/^0 worse/)).toBeNull();
		await expect(canvas.getByText('not compared')).toBeVisible();
		const [first] = canvas.getAllByRole('button', { expanded: false });
		if (!first) throw new Error('no training to open');
		await userEvent.click(first);
		await expect(canvas.getByRole('rowheader', { name: /^Not compared/ })).toBeVisible();
		await expect(canvas.queryByRole('columnheader', { name: 'Old model' })).toBeNull();
	}}
/>

<Story
	name="One failed"
	args={{ runs: [failedRunFixture()], current: 'qwen3-4b-decisions-2' }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('Failed')).toBeVisible();
		await expect(canvas.getByText(/could not be put live/)).toBeVisible();
		await expect(canvas.getByText(/no training has replaced it yet/)).toBeVisible();
	}}
/>

<Story
	name="None yet"
	args={{ runs: [], current: 'qwen3-4b-decisions-2' }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText(/The first one will show here/)).toBeVisible();
	}}
/>
