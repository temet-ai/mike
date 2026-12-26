<script lang="ts" module>
	import type { WeekLabels } from '$lib/decisions/weekly';

	export const WEEKS_HEADING: Record<WeekLabels, string> = {
		mixed: 'Matched its label, by week',
		claude: 'Same answer as Claude, by week',
		events: 'Clues for the answer, by week'
	};
</script>

<script lang="ts">
	import type { ResolvedPathname } from '$app/types';
	import type { DecisionPointRow } from '$lib/api/decisions';
	import {
		DataTable,
		DataTableCell,
		DataTableGroupRow,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import { RateCell } from '$lib/components/ui/rate-cell';
	import { groupByArea } from '$lib/decisions/areas';
	import { formatCount } from '$lib/decisions/format';
	import { pointWeeks, weekHeading, type DetailLine } from '$lib/decisions/weekly';
	import { counted } from '$lib/decisions/words';
	import SkeletonRows from './SkeletonRows.svelte';

	interface Props {
		/** Mondays, oldest first. Null until the first answer. */
		weeks: string[] | null;
		/** Every point, one line per answerer. */
		points?: DecisionPointRow[];
		/** Whose labels the points are held against. */
		labels?: WeekLabels;
		hrefOf?: (point: string) => ResolvedPathname;
		/** The weekly lines of a single point, in place of `points`. */
		lines?: DetailLine[];
		dimmed?: boolean;
	}

	const { weeks, points = [], labels = 'mixed', hrefOf, lines, dimmed = false }: Props = $props();

	const columns = $derived<DataTableColumn[]>([
		{ key: 'point', label: lines ? 'Week of' : 'Point', width: '370px' },
		...(weeks ?? []).map((week) => ({ key: week, label: weekHeading(week), width: '96px' }))
	]);
	const groups = $derived(groupByArea(points));
</script>

<DataTable
	label={lines ? 'By week' : WEEKS_HEADING[labels]}
	{columns}
	stickyTop="44px"
	class="decision-weeks"
	data-quiet={dimmed ? '' : undefined}
	data-single={lines ? '' : undefined}
	aria-busy={weeks === null}
>
	{#if weeks === null}
		<SkeletonRows columns={1} />
	{:else if lines}
		{#each lines as line (line.key)}
			<tbody data-line={line.key}>
				{#each line.rows as cells, i (cells.answerer?.id ?? '')}
					<DataTableRow>
						<DataTableCell class="weeks__name">
							<span class="weeks__point">
								<span class={i === 0 ? 'weeks__label' : 'sr-only'}>
									{#if line.tip && i === 0}
										<Tooltip text={line.tip}>
											{#snippet child({ props })}
												<span class="weeks__tip" {...props}>{line.label}</span>
											{/snippet}
										</Tooltip>
									{:else}
										{line.label}
									{/if}
								</span>
								{#if cells.answerer !== null}
									<span class="weeks__answerer" title={cells.answerer.id}>
										{cells.answerer.name}
									</span>
								{/if}
							</span>
						</DataTableCell>
						{#if line.kind === 'rate'}
							{#each line.rows[i]?.cells ?? [] as cell, w (weeks[w])}
								<DataTableCell class="weeks__cell"><RateCell {...cell} /></DataTableCell>
							{/each}
						{:else}
							{#each line.rows[i]?.cells ?? [] as cell, w (weeks[w])}
								<DataTableCell class="weeks__cell">
									<span class="weeks__num">{cell}</span>
								</DataTableCell>
							{/each}
						{/if}
					</DataTableRow>
				{/each}
			</tbody>
		{/each}
	{:else}
		{#each groups as group (group.area.key)}
			<tbody>
				<DataTableGroupRow
					colspan={columns.length}
					label={group.area.label}
					note={counted(group.rows.length, 'point')}
				/>
			</tbody>
			{#each group.rows as point (point.point)}
				{@const answered = pointWeeks(point.weekly ?? [], weeks, labels)}
				<tbody class="weeks__row" data-point={point.point}>
					{#each answered.length > 0 ? answered : [null] as line, i (line?.answerer.id ?? '')}
						<DataTableRow>
							<DataTableCell class="weeks__name">
								<span class="weeks__point">
									{#if i === 0 && hrefOf}
										<a class="weeks__link" href={hrefOf(point.point)}>{point.label}</a>
									{:else}
										<span class="sr-only">{point.label}</span>
									{/if}
									{#if line !== null && answered.length > 1}
										<span class="weeks__answerer" title={line.answerer.id}>
											{line.answerer.name}
										</span>
									{/if}
								</span>
							</DataTableCell>
							{#if line === null}
								<DataTableCell colspan={weeks.length} class="weeks__none">no calls</DataTableCell>
							{:else}
								{#each line.cells as cell, w (weeks[w])}
									<DataTableCell class="weeks__cell">
										{#if cell.kind === 'share'}
											<RateCell
												right={cell.right}
												total={cell.total}
												asked={cell.asked}
												title={cell.title}
											/>
										{:else}
											<span class="weeks__clues" title={cell.title}>
												<span class="sr-only">{cell.title}</span>
												{#if cell.for + cell.against > 0}
													<span aria-hidden="true">{formatCount(cell.for)} for</span>
													<span aria-hidden="true">{formatCount(cell.against)} against</span>
												{/if}
											</span>
										{/if}
									</DataTableCell>
								{/each}
							{/if}
						</DataTableRow>
					{/each}
				</tbody>
			{/each}
		{/each}
	{/if}
</DataTable>

<style>
	:global(.decision-weeks) {
		--dt-cell-x: var(--space-2);
		--dt-cell-y: 0px;
		--dt-edge-x: var(--space-3);
		/* The cyan bar is for proven cases, and no label here is proof. */
		--rate-cell-fill: var(--border-strong);
	}
	/* Under the heading of a part, whose edge lies further in. */
	:global(.decision-weeks[data-single]) {
		--dt-edge-x: var(--space-4);
	}
	:global(.decision-weeks[data-quiet]) {
		--rate-cell-text: var(--text-3);
		color: var(--text-3);
	}
	.weeks__row {
		position: relative;
	}
	:global(.decision-weeks td.weeks__cell) {
		padding: 0;
	}
	:global(.decision-weeks td.weeks__name),
	:global(.decision-weeks td.weeks__none) {
		vertical-align: middle;
	}
	:global(.decision-weeks td.weeks__none) {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.weeks__point {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: var(--control-h);
		overflow-wrap: anywhere;
	}
	.weeks__link {
		color: var(--text-strong);
		text-decoration: none;
	}
	.weeks__link::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.weeks__link:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.weeks__link:focus-visible {
		outline: none;
	}
	.weeks__link:focus-visible::after {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
	.weeks__label {
		color: var(--text-2);
	}
	.weeks__tip {
		cursor: help;
	}
	.weeks__answerer {
		flex: none;
		max-width: 60%;
		margin-left: auto;
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.weeks__num {
		display: block;
		padding: 0 var(--space-2);
		font-size: var(--text-xs);
		line-height: var(--control-h);
		font-variant-numeric: tabular-nums lining-nums;
	}
	.weeks__clues {
		display: flex;
		flex-direction: column;
		justify-content: center;
		min-height: var(--control-h);
		padding: 0 var(--space-2);
		color: var(--text-3);
		font-size: var(--text-xs);
		line-height: 15px;
		font-variant-numeric: tabular-nums lining-nums;
	}
</style>
