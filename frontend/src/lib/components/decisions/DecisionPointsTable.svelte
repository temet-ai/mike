<script lang="ts">
	import { CircleOff, Search } from '@lucide/svelte';
	import type { ResolvedPathname } from '$app/types';
	import type { PointState, PointSummary } from '$lib/api/decisions';
	import FilteredEmptyState from '$lib/components/shared/FilteredEmptyState.svelte';
	import { Button } from '$lib/components/ui/button';
	import { CountFilter, type CountFilterItem } from '$lib/components/ui/count-filter';
	import {
		DataTable,
		DataTableGroupRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { groupByArea } from '$lib/decisions/areas';
	import { commonAnswerer, type Sort } from '$lib/decisions/list';
	import { counted, STATES } from '$lib/decisions/words';
	import DecisionPointRow from './DecisionPointRow.svelte';
	import SkeletonRows from './SkeletonRows.svelte';
	import { STATE_LOOK } from './StateGlyph.svelte';

	interface Props {
		/** Null until the first answer. */
		points: PointSummary[] | null;
		/** The ids on show, in order. The table never works out an order of its own. */
		shown: string[];
		states?: Partial<Record<PointState, number>>;
		state: PointState | null;
		sort: Sort | null;
		query?: string;
		/** A new window is on its way: the rows stay and their figures step back. */
		busy?: boolean;
		/** The whole layer is off. */
		dimmed?: boolean;
		now?: number;
		hrefOf: (point: string) => ResolvedPathname;
		onState: (state: PointState | null) => void;
		onSort: (key: string) => void;
		onAreaOrder: () => void;
		onClear: () => void;
	}

	const {
		points,
		shown,
		states,
		state,
		sort,
		query = '',
		busy = false,
		dimmed = false,
		now = Date.now(),
		hrefOf,
		onState,
		onSort,
		onAreaOrder,
		onClear
	}: Props = $props();

	const COLUMNS: DataTableColumn[] = [
		{
			key: 'point',
			label: 'Point',
			width: '318px',
			tooltip:
				'The grey text after a name is the version of its questions. A point without "off" or "record only" is on.'
		},
		{
			key: 'asked',
			label: 'Asked',
			width: '104px',
			align: 'end',
			sortable: true,
			tooltip:
				'Times mike asked. Under it: out of how many times it could have asked, and how many it skipped.'
		},
		{
			key: 'answered',
			label: 'Answered',
			width: '100px',
			align: 'end',
			sortable: true,
			tooltip:
				'Times an answer came back. "Not sent" means the model was busy or unreachable, so mike did not ask it.'
		},
		{
			key: 'applied',
			label: 'Applied',
			width: '84px',
			align: 'end',
			sortable: true,
			tooltip: 'Times mike acted on the answer, and when it last did.'
		},
		{
			key: 'time',
			label: 'Time',
			width: '92px',
			align: 'end',
			sortable: true,
			tooltip:
				'Half of the answers took this long or less. Under it: 95 of 100 took this long or less. "In all" runs from asking to having the answer, waiting included.'
		},
		{
			key: 'proven',
			label: 'Proven right',
			width: '96px',
			align: 'end',
			sortable: true,
			tooltip:
				'Checked against something other than a model: you, git, a later step in the session or a fixed rule. The number beside the share counts the cases.'
		},
		{
			key: 'clues',
			label: 'Clues',
			width: '100px',
			align: 'end',
			sortable: true,
			tooltip:
				'Later events that point to right or wrong and leave room for doubt, such as a follow-up mail, from sources that mike does not accept as proof.'
		},
		{
			key: 'same',
			label: 'Same answer as',
			width: '144px',
			tooltip: 'How often Claude or Jev gave the same answer. Both can be wrong together.'
		},
		{
			key: 'effect',
			label: 'Took effect',
			width: '100px',
			align: 'end',
			sortable: true,
			tooltip: 'Times a receipt shows that the result reached the place it was meant for.'
		}
	];

	const filterItems = $derived<CountFilterItem[]>([
		{ value: 'all', label: 'All', count: points?.length },
		...STATES.map(({ value, word }) => ({
			value,
			label: word,
			count: points === null ? undefined : states?.[value],
			icon: STATE_LOOK[value].icon,
			iconColor: STATE_LOOK[value].color
		}))
	]);
	const byId = $derived(new Map((points ?? []).map((p) => [p.point, p])));
	const rows = $derived(shown.flatMap((id) => byId.get(id) ?? []));
	const groups = $derived(groupByArea(rows));
	const usual = $derived(commonAnswerer(points ?? []));
	const emptyState = $derived(STATES.find((s) => s.value === state)?.empty);
	const plainState = $derived(query.trim() === '' && emptyState !== undefined);
</script>

{#snippet row(point: PointSummary)}
	<DecisionPointRow {point} href={hrefOf(point.point)} {usual} {now} />
{/snippet}

<div class="edge mech-group" style:--edge-pad="1px" data-slot="decision-points-table">
	<div class="head">
		<CountFilter
			items={filterItems}
			value={state ?? 'all'}
			aria-label="State"
			onValueChange={(value) => onState(value === 'all' ? null : (value as PointState))}
		/>
		{#if sort !== null}
			<Button variant="ghost" size="sm" onclick={onAreaOrder}>Area order</Button>
		{:else if usual !== null}
			<p class="usual">Last answered by {usual} unless a row names another</p>
		{/if}
	</div>
	{#if points !== null && rows.length === 0}
		{#if points.length === 0}
			<FilteredEmptyState
				icon={CircleOff}
				filtered={false}
				emptyText="This mike lists no decision points"
				filteredText=""
			/>
		{:else}
			<FilteredEmptyState
				icon={Search}
				filtered
				emptyText=""
				filteredText={plainState ? (emptyState ?? '') : 'No points match'}
				onClearFilters={onClear}
			/>
		{/if}
	{:else}
		<DataTable
			label="Decision points"
			columns={COLUMNS}
			{sort}
			{onSort}
			stickyTop="44px"
			class="decision-points"
			data-quiet={busy || dimmed ? '' : undefined}
			aria-busy={busy || points === null}
		>
			{#if points === null}
				<SkeletonRows columns={COLUMNS.length} height={74} />
			{:else if sort !== null}
				{#each rows as point (point.point)}{@render row(point)}{/each}
			{:else}
				{#each groups as group (group.area.key)}
					<tbody>
						<DataTableGroupRow
							colspan={COLUMNS.length}
							label={group.area.label}
							note={counted(group.rows.length, 'point')}
						/>
					</tbody>
					{#each group.rows as point (point.point)}{@render row(point)}{/each}
				{/each}
			{/if}
		</DataTable>
	{/if}
</div>

<style>
	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-4);
		min-height: 44px;
		padding: 0 var(--space-3);
	}
	.usual {
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-xs);
		text-align: right;
		overflow-wrap: anywhere;
	}
	.edge :global(.decision-points) {
		--dt-cell-x: var(--space-2);
		--dt-cell-y: 9px;
		--dt-edge-x: var(--space-3);
	}
	.edge :global(.decision-points[data-quiet]) {
		--point-figure: var(--text-3);
		--rate-cell-text: var(--text-3);
		--rate-cell-fill: var(--border-strong);
	}
</style>
