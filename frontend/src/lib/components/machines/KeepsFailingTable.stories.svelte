<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, waitFor, within } from 'storybook/test';
	import { FAILING } from '$lib/test-support/stateFixtures';
	import { failureRows } from './failing';
	import KeepsFailingTable from './KeepsFailingTable.svelte';

	const { Story } = defineMeta({
		title: 'Machines/KeepsFailingTable',
		component: KeepsFailingTable,
		tags: ['autodocs']
	});

	const [PROMOTE, , , WORKER] = FAILING;

	const row = (anchor: string): HTMLElement => {
		const hit = document.getElementById(anchor);
		if (!hit) throw new Error(`no row ${anchor}`);
		return hit;
	};
	const named = (name: string) => within(row(FAILING.find((f) => f.name === name)!.anchor));
</script>

<Story
	name="Every shape of a failure"
	args={{ rows: failureRows(FAILING) }}
	beforeEach={() => {
		window.location.hash = WORKER!.anchor;
		return () => history.replaceState(null, '', window.location.pathname + window.location.search);
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByRole('rowgroup')).toHaveLength(FAILING.length + 1);

		// The row the address names is marked, and the mark follows the address.
		await waitFor(() => expect(row(WORKER!.anchor)).toHaveAttribute('aria-current', 'true'));
		window.location.hash = PROMOTE!.anchor;
		await waitFor(() => expect(row(PROMOTE!.anchor)).toHaveAttribute('aria-current', 'true'));
		await expect(row(WORKER!.anchor)).not.toHaveAttribute('aria-current');

		const report = named('learning_promote').getByRole('link', {
			name: /^Open the report of 10 Dec, \d\d:33$/
		});
		await expect(report).toHaveAttribute('href', '/api/scheduled-jobs/runs/48213/report');
		await expect(report).toHaveAttribute('target', '_blank');
		await expect(
			named('learning_promote').getByRole('link', { name: 'Open scheduled jobs' })
		).toHaveAttribute('href', expect.stringMatching(/\/#scheduled-jobs$/));

		await expect(named('learning_promote').getByText('job on omit')).toBeVisible();

		const audit = named('usage_audit');
		await expect(audit.getAllByRole('listitem')).toHaveLength(4);
		await expect(audit.getByText('/home/op/.local/state/mike-audit/2026-12-06.txt')).toBeVisible();
		await expect(audit.queryByRole('link', { name: /report/ })).not.toBeInTheDocument();

		const relations = named('lesson_relations');
		await expect(
			relations.getByText('Latest failure, for another reason, ended with exit code 2')
		).toBeVisible();
		await expect(relations.getByText(/too many clients already/)).toBeVisible();

		const worker = named('memory_keeper');
		await expect(worker.getAllByText('Scheduled passes')).toHaveLength(2);
		await expect(worker.getByText('Event passes')).toBeVisible();
		await expect(worker.queryAllByRole('link')).toHaveLength(0);
		for (const count of ['212', '9', '57']) await expect(worker.getByText(count)).toBeVisible();
		// The long reason is all there and wraps inside its cell.
		const long = worker.getByText(/RETURNING id$/);
		await expect(long.scrollWidth).toBeLessThanOrEqual(long.clientWidth + 1);
	}}
>
	{#snippet template(args)}
		<div style="max-width: 1240px; padding: 12px;">
			<KeepsFailingTable {...args} />
		</div>
	{/snippet}
</Story>
