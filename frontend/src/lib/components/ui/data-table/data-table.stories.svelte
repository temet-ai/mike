<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, within } from 'storybook/test';
	import { Root as DataTable, Row, Cell, GroupRow } from './index';
	import type { DataTableColumn, DataTableSort } from './index';

	const { Story } = defineMeta({
		title: 'UI/DataTable',
		component: DataTable,
		tags: ['autodocs']
	});

	const COLUMNS: DataTableColumn[] = [
		{ key: 'rule', label: 'Rule' },
		{ key: 'found', label: 'Found', align: 'end', tooltip: 'Findings edits added.' },
		{ key: 'open', label: 'Open', align: 'end' },
		{ key: 'replaces', label: 'Replaces' }
	];

	const SORTED: DataTableColumn[] = [
		{ key: 'machine', label: 'Machine', width: '200px' },
		{ key: 'calls', label: 'Calls', align: 'end', width: '120px', sortable: true },
		{ key: 'time', label: 'Slowest time', align: 'end', sortable: true, tooltip: 'In ms.' }
	];
	const MACHINES = [
		{ name: 'desk', calls: 40, time: 900 },
		{ name: 'laptop', calls: 12, time: 1600 }
	];
	let sort = $state<DataTableSort | null>(null);
	const machines = $derived(
		sort === null
			? MACHINES
			: [...MACHINES].sort((a, b) => (sort?.key === 'calls' ? b.calls - a.calls : b.time - a.time))
	);
</script>

<Story
	name="Composed"
	play={async ({ canvas, canvasElement }) => {
		const table = canvas.getByRole('table', { name: 'Rules' });
		await expect(table).toBeVisible();
		await expect(within(table).getAllByRole('columnheader')).toHaveLength(4);
		await expect(canvas.getByRole('rowheader', { name: 'rust · 2' })).toBeVisible();
		const row = canvasElement.querySelector<HTMLElement>('[data-slot="data-table-row"]')!;
		const before = row.getBoundingClientRect().height;
		await userEvent.hover(row);
		await expect(row.getBoundingClientRect().height).toBe(before);
		const found = canvas.getByText('120');
		await expect(found).toHaveAttribute('data-align', 'end');
		const long = canvas.getByText(/pre-commit hook that greps/);
		await expect(long.scrollWidth).toBeLessThanOrEqual(long.clientWidth + 1);

		const sorted = within(canvas.getByRole('table', { name: 'Machines' }));
		await expect(sorted.getByRole('rowheader', { name: /Office/ })).toHaveTextContent('2 rows');
		const heads = sorted.getAllByRole('columnheader');
		const widths = heads.map((head) => head.getBoundingClientRect().width);
		const [machine, calls] = widths;
		await expect([machine, calls]).toEqual([200, 120]);
		await expect(heads[2]).toHaveAttribute('aria-sort', 'none');
		await userEvent.click(sorted.getByRole('button', { name: 'Slowest time' }));
		await expect(heads[2]).toHaveAttribute('aria-sort', 'descending');
		await expect(sorted.getAllByRole('cell')[0]).toHaveTextContent('laptop');
		await expect(heads.map((head) => head.getBoundingClientRect().width)).toEqual(widths);
	}}
>
	{#snippet template()}
		<div class="w-[560px]">
			<DataTable label="Rules" columns={COLUMNS}>
				<tbody>
					<GroupRow colspan={4} label="rust · 2" />
					<Row>
						<Cell mono>rust-no-comments</Cell>
						<Cell align="end" mono>120</Cell>
						<Cell align="end" mono tone="quiet">0</Cell>
						<Cell tone="quiet">—</Cell>
					</Row>
					<Row>
						<Cell mono>rust-temp-dir</Cell>
						<Cell align="end" mono>7</Cell>
						<Cell align="end" mono>3</Cell>
						<Cell>
							A pre-commit hook that greps for hand-rolled temporary directories and rejects the
							commit with a message naming the helper to use instead.
						</Cell>
					</Row>
				</tbody>
				<tfoot>
					<Row>
						<Cell>All rules</Cell>
						<Cell align="end" mono>127</Cell>
						<Cell align="end" mono>3</Cell>
						<Cell tone="quiet">—</Cell>
					</Row>
				</tfoot>
			</DataTable>
		</div>
		<div class="mt-6 w-[560px]">
			<DataTable
				label="Machines"
				columns={SORTED}
				{sort}
				onSort={(key) => (sort = { key, dir: 'desc' })}
				stickyTop="0px"
			>
				<tbody>
					<GroupRow colspan={3} label="Office" note="2 rows" />
					{#each machines as machine (machine.name)}
						<Row>
							<Cell>{machine.name}</Cell>
							<Cell align="end" mono>{machine.calls}</Cell>
							<Cell align="end" mono>{machine.time}</Cell>
						</Row>
					{/each}
				</tbody>
			</DataTable>
		</div>
	{/snippet}
</Story>
