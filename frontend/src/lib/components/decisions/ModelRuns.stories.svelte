<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, within } from 'storybook/test';
	import { failedRunFixture, modelRunsFixture } from '$lib/decisions/__fixtures__/modelRuns';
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

{#snippet template(args: { runs: ReturnType<typeof modelRunsFixture> | null })}
	<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
		<ModelRuns runs={args.runs} {labels} />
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
	name="One failed"
	args={{ runs: [failedRunFixture()] }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('Failed')).toBeVisible();
		await expect(canvas.getByText('Training failed')).toBeVisible();
		await expect(canvas.getByText(/No training has put a new model in use/)).toBeVisible();
	}}
/>

<Story
	name="None yet"
	args={{ runs: [] }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText(/trains every night from 22:05/)).toBeVisible();
	}}
/>
