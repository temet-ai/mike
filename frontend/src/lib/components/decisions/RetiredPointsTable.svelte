<script lang="ts">
	import { Archive } from '@lucide/svelte';
	import type { RetiredPoint } from '$lib/api/decisions';
	import FilteredEmptyState from '$lib/components/shared/FilteredEmptyState.svelte';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { formatCount, formatDate, NO_VALUE } from '$lib/decisions/format';
	import SkeletonRows from './SkeletonRows.svelte';

	interface Props {
		/** Null until the first answer. */
		points: RetiredPoint[] | null;
	}

	const { points }: Props = $props();

	const COLUMNS: DataTableColumn[] = [
		{ key: 'name', label: 'Name', width: '260px' },
		{ key: 'last', label: 'Last asked', width: '150px' },
		{ key: 'records', label: 'Records', width: '110px', align: 'end' },
		{ key: 'use', label: 'What the records still show' }
	];
</script>

<div class="edge mech-group" style:--edge-pad="1px" data-slot="retired-points">
	<p class="lede">
		mike no longer asks these. Their records are kept and count in no figure on the other views.
	</p>
	{#if points !== null && points.length === 0}
		<FilteredEmptyState
			icon={Archive}
			filtered={false}
			emptyText="No retired points"
			filteredText=""
		/>
	{:else}
		<DataTable label="Retired points" columns={COLUMNS} aria-busy={points === null}>
			{#if points === null}
				<SkeletonRows columns={COLUMNS.length} />
			{:else}
				<tbody>
					{#each points as point (point.name)}
						<DataTableRow class="retired__row">
							<DataTableCell mono>{point.name}</DataTableCell>
							<DataTableCell>{formatDate(point.last_asked_at)}</DataTableCell>
							<DataTableCell align="end" mono>
								{point.records === undefined ? NO_VALUE : formatCount(point.records)}
							</DataTableCell>
							<DataTableCell>{point.use ?? NO_VALUE}</DataTableCell>
						</DataTableRow>
					{/each}
				</tbody>
			{/if}
		</DataTable>
	{/if}
</div>

<style>
	.lede {
		margin: 0;
		padding: var(--space-3);
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.edge :global(.retired__row > td) {
		color: var(--text-2);
	}
</style>
