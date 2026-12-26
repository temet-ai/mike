<script lang="ts">
	import { getContext } from 'svelte';
	import { Search } from '@lucide/svelte';
	import { COLLAPSE_STORE_KEY } from '$lib/context-keys';
	import type { CollapseStore } from '$lib/stores/collapseState.svelte';
	import { formatRelative } from '$lib/time';
	import {
		modeIsSetting,
		offReason,
		type DecisionMode,
		type DecisionPointRow,
		type DecisionsCalibration
	} from '$lib/api/decisions';
	import { ENDED_AREA, groupByArea } from '$lib/decisions/areas';
	import { formatSpend, hasHistory, matchesFilter, rowLabel } from '$lib/decisions/calibration';
	import { checkedRows, weekHeading, weekTip } from '$lib/decisions/weekly';
	import FilteredEmptyState from '$lib/components/shared/FilteredEmptyState.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import SearchField from '$lib/components/shared/SearchField.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import { RateCell } from '$lib/components/ui/rate-cell';
	import DecisionPointDetail from './DecisionPointDetail.svelte';
	import SettingsSection from './SettingsSection.svelte';

	interface Props {
		calibration: DecisionsCalibration | null;
		loadError?: string | null;
		onRetry?: () => void;
		onModeChange?: (point: string, mode: DecisionMode) => void;
		savingPoints?: string[];
		rowErrors?: Record<string, string | null>;
		now?: number;
	}

	const {
		calibration,
		loadError = null,
		onRetry,
		onModeChange,
		savingPoints = [],
		rowErrors = {},
		now = Date.now()
	}: Props = $props();

	const RIGHT_TIP =
		'The share that was right, then the number of labels. Under 10 labels it shows the number right out of the total.';

	const collapseStore = getContext<CollapseStore | undefined>(COLLAPSE_STORE_KEY);
	let localCollapsed = $state<Record<string, boolean>>({ [ENDED_AREA.key]: true });
	let query = $state('');
	/** Groups closed by hand while a filter is on, for that filter text only. */
	let closedInFilter = $state<{ query: string; keys: string[] }>({ query: '', keys: [] });
	let openPoint = $state<string | null>(null);

	collapseStore?.setDefault(groupKey(ENDED_AREA.key), true);

	const filtering = $derived(query.trim() !== '');
	const closedNow = $derived(closedInFilter.query === query ? closedInFilter.keys : []);

	function groupKey(key: string): string {
		return `decisions:group:${key}`;
	}
	function groupOpen(key: string): boolean {
		if (filtering) return !closedNow.includes(key);
		if (collapseStore) return collapseStore.isExpanded(groupKey(key), true);
		return !(localCollapsed[key] ?? false);
	}
	function toggleGroup(key: string): void {
		if (filtering) {
			const keys = closedNow.includes(key)
				? closedNow.filter((k) => k !== key)
				: [...closedNow, key];
			closedInFilter = { query, keys };
			return;
		}
		if (collapseStore) {
			collapseStore.toggle(groupKey(key));
			return;
		}
		localCollapsed = { ...localCollapsed, [key]: !(localCollapsed[key] ?? false) };
	}
	function toggleRow(point: string): void {
		openPoint = openPoint === point ? null : point;
	}

	const rows = $derived(calibration?.points ?? []);
	const weeks = $derived(calibration?.weeks ?? []);
	const shown = $derived(rows.filter((r) => matchesFilter(r, query)));
	const groups = $derived(groupByArea(shown));
	const layerOff = $derived(calibration !== null && !calibration.layer.on);
	const showTable = $derived(!layerOff || hasHistory(rows));
	const lastReview = $derived(
		calibration?.last_loop_at
			? `Last review ${formatRelative(calibration.last_loop_at, now)}`
			: 'No review yet'
	);

	function errorOf(row: DecisionPointRow): string | null {
		return rowErrors[row.point] ?? null;
	}
	function isOpen(row: DecisionPointRow): boolean {
		return openPoint === row.point || errorOf(row) !== null;
	}
	/** Off or shadow, said after the name; a fleet's own mode is not the point's to show. */
	function modeMark(row: DecisionPointRow): string | null {
		return modeIsSetting(row) && row.mode !== 'on' ? row.mode : null;
	}
	function findingsMark(row: DecisionPointRow): string | null {
		const n = row.score?.findings.length ?? 0;
		return n === 0 ? null : `${n} ${n === 1 ? 'finding' : 'findings'}`;
	}
</script>

<SettingsSection title="Decision points" id="decision-points" testId="decisions-calibration">
	{#snippet action()}
		<SearchField label="Filter decision points" bind:value={query} placeholder="Filter" />
	{/snippet}

	{#if loadError !== null}
		<div class="dcp-pad">
			<LoadErrorBanner title="Couldn't load decision points" detail={loadError} {onRetry} />
		</div>
	{:else if calibration?.weeks === undefined}
		<div class="dcp-skeleton" aria-hidden="true">
			<div class="dcp-skel" data-motion="wait"></div>
			<div class="dcp-skel" data-motion="wait"></div>
			<div class="dcp-skel" data-motion="wait"></div>
		</div>
	{:else}
		{@const spend = calibration.spend}
		<div
			class="dcp-spend"
			data-slot="decisions-spend"
			data-reached={spend?.reached ? '' : undefined}
		>
			{#if spend}
				<span>
					{#if spend.ceiling_usd > 0}
						Spent today {formatSpend(spend.today_usd)} of ${spend.ceiling_usd.toFixed(2)} ceiling
					{:else}
						Spent today {formatSpend(spend.today_usd)}, no daily ceiling
					{/if}
				</span>
				{#if spend.reached}
					<span class="dcp-spend__reached" role="status">
						Daily ceiling reached: Jev's points are off until 02:00 SAST.
					</span>
				{/if}
			{/if}
			<span class="dcp-spend__review">{lastReview}</span>
		</div>

		{#if layerOff}
			<div class="dcp-off" data-slot="decisions-off" role="status">
				<span class="machine dcp-off__label">Decisions off</span>
				<span class="dcp-off__reason">{offReason(calibration.layer)}</span>
				{#if showTable}
					<span class="dcp-off__note">Earlier weeks are shown below.</span>
				{/if}
			</div>
		{/if}

		{#if showTable}
			{#if filtering && groups.length === 0}
				<div class="dcp-pad">
					<FilteredEmptyState
						icon={Search}
						filtered={true}
						emptyText="No decision points"
						filteredText="No decision points match"
						clearLabel="Clear filter"
						onClearFilters={() => (query = '')}
					/>
				</div>
			{:else}
				<div class="dcp-frame">
					<div
						class="dcp-scroll"
						data-slot="decisions-table"
						data-dim={layerOff ? '' : undefined}
						style:--weeks={weeks.length}
					>
						<div class="dcp-table" role="table" aria-label="Decision points">
							<div class="dcp-head machine" role="rowgroup">
								<div class="dcp-grid" role="row">
									<span class="dcp-head__over" role="columnheader" aria-colspan={weeks.length}>
										<Tooltip text={RIGHT_TIP}>
											{#snippet child({ props })}
												<span class="dcp-tip" {...props}>Right, on labels Jev did not write</span>
											{/snippet}
										</Tooltip>
									</span>
								</div>
								<div class="dcp-grid" role="row">
									<span class="dcp-head__point" role="columnheader">Point</span>
									{#each weeks as week, i (week)}
										<span class="dcp-head__week" role="columnheader">
											<Tooltip text={weekTip(week, i === weeks.length - 1)}>
												{#snippet child({ props })}
													<span class="dcp-tip" {...props}>{weekHeading(week)}</span>
												{/snippet}
											</Tooltip>
										</span>
									{/each}
								</div>
							</div>

							{#each groups as group (group.area.key)}
								{@const open = groupOpen(group.area.key)}
								<div role="rowgroup">
									<div role="row">
										<div role="cell" aria-colspan={weeks.length + 1}>
											<button
												type="button"
												class="dcp-grid dcp-group"
												data-open={open ? '' : undefined}
												aria-expanded={open}
												title="Click to {open ? 'hide' : 'show'} {group.area.label} points"
												onclick={() => toggleGroup(group.area.key)}
											>
												<span class="dcp-group__label machine">{group.area.label}</span>
												<span class="dcp-group__count">
													{group.rows.length}
													{group.rows.length === 1 ? 'point' : 'points'}
												</span>
											</button>
										</div>
									</div>

									{#if open}
										{#each group.rows as row (row.point)}
											{@render pointRow(row)}
											{#if isOpen(row)}
												<DecisionPointDetail
													{row}
													{weeks}
													holds={calibration.lesson_holds ?? []}
													windowDays={calibration.window_days}
													saving={savingPoints.includes(row.point)}
													error={errorOf(row)}
													{onModeChange}
												/>
											{/if}
										{/each}
									{/if}
								</div>
							{/each}
						</div>
					</div>
				</div>
			{/if}
		{/if}
	{/if}
</SettingsSection>

{#snippet pointRow(row: DecisionPointRow)}
	{@const lines = checkedRows(row.weekly ?? [], weeks)}
	{@const mode = modeMark(row)}
	{@const findings = findingsMark(row)}
	<!-- The whole block takes the click; the name inside it is the button for keys and screen readers. -->
	<div
		class="dcp-data"
		class:dcp-data--open={isOpen(row)}
		class:dcp-data--off={mode === 'off'}
		role="presentation"
		data-point={row.point}
		onclick={() => toggleRow(row.point)}
	>
		{#each lines.length > 0 ? lines : [null] as line, i (line?.answerer.id ?? '')}
			<div class="dcp-grid" role="row">
				<span class="dcp-point" role="rowheader">
					{#if i === 0}
						<button type="button" class="dcp-point__btn" aria-expanded={isOpen(row)}>
							<Tooltip text={row.point}>
								{#snippet child({ props })}
									<span class="dcp-point__name" {...props}>{rowLabel(row)}</span>
								{/snippet}
							</Tooltip>
						</button>
						{#if mode !== null}<span class="dcp-mark">{mode}</span>{/if}
						{#if findings !== null}
							<span class="dcp-mark dcp-mark--findings">{findings}</span>
						{/if}
					{:else}
						<span class="sr-only">{rowLabel(row)}</span>
					{/if}
					{#if line !== null && lines.length > 1}
						<span class="dcp-answerer" title={line.answerer.id}>{line.answerer.name}</span>
					{/if}
				</span>
				{#if line === null}
					<span class="dcp-none" role="cell" aria-colspan={weeks.length}>
						{mode === 'off' ? '' : 'no calls'}
					</span>
				{:else}
					{#each line.cells as cell, w (weeks[w])}
						<RateCell {...cell} role="cell" />
					{/each}
				{/if}
			</div>
		{/each}
	</div>
{/snippet}

<style>
	.dcp-pad {
		padding: var(--space-3) calc(var(--edge-md) + var(--space-2));
	}
	.dcp-skeleton {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--space-3) calc(var(--edge-md) + var(--space-2));
	}
	.dcp-skel {
		height: var(--control-h);
		background: var(--surface-2);
	}
	.dcp-spend {
		box-sizing: border-box;
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-2);
		min-height: var(--control-h);
		padding: var(--space-2) var(--space-3);
		border-bottom: var(--hairline) solid var(--border-subtle);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		font-variant-numeric: tabular-nums;
		color: var(--text-2);
	}
	.dcp-spend[data-reached] {
		background: var(--surface-2);
	}
	.dcp-spend__reached {
		color: var(--text-1);
	}
	.dcp-spend__review {
		margin-left: auto;
		color: var(--text-3);
	}
	.dcp-off {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-2);
		min-height: var(--control-h);
		padding: var(--space-2) var(--space-3);
		border-bottom: var(--hairline) solid var(--border-subtle);
		background: var(--surface-2);
	}
	.dcp-off__label {
		font-size: var(--text-xs);
		color: var(--text-1);
	}
	.dcp-off__reason {
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.dcp-off__note {
		font-size: var(--text-xs);
		color: var(--text-3);
	}
	.dcp-frame {
		container-type: inline-size;
		min-width: 0;
	}
	.dcp-scroll {
		--dcp-week: 4.5rem;
		--dcp-cols: minmax(0, 1fr) repeat(var(--weeks), var(--dcp-week));
		min-width: 0;
		color: var(--text-1);
	}
	@media (min-width: 1500px) {
		.dcp-scroll {
			--dcp-week: 6rem;
		}
	}
	/* Scrolling sideways would stop the week header from staying in view, so only a narrow card does. */
	@container (max-width: 53rem) {
		.dcp-scroll {
			overflow-x: auto;
		}
		.dcp-table {
			min-width: 53rem;
		}
	}
	.dcp-scroll[data-dim] {
		color: var(--text-3);
	}
	.dcp-scroll[data-dim],
	.dcp-data--off {
		--rate-cell-text: var(--text-3);
		--rate-cell-fill: var(--border-strong);
	}
	.dcp-grid {
		display: grid;
		grid-template-columns: var(--dcp-cols);
		align-items: center;
	}
	.dcp-head {
		position: sticky;
		/* Under the app's top bar. */
		top: 44px;
		z-index: 1;
		border-bottom: var(--hairline) solid var(--border-subtle);
		background: var(--surface-2);
		color: var(--text-2);
		font-size: var(--text-xs);
	}
	.dcp-head > .dcp-grid {
		min-height: var(--space-5);
	}
	.dcp-head__over {
		grid-column: 2 / -1;
		padding-inline: var(--space-2);
		color: var(--text-3);
	}
	.dcp-head__point {
		padding-inline: var(--space-3) var(--space-2);
	}
	.dcp-head__week {
		font-variant-numeric: lining-nums;
		padding-inline: var(--space-2);
		white-space: nowrap;
	}
	.dcp-tip {
		cursor: help;
	}
	.dcp-group {
		box-sizing: border-box;
		width: 100%;
		min-height: var(--control-h);
		padding: 0;
		border: 0;
		border-bottom: var(--hairline) solid var(--border-subtle);
		background: var(--surface-2);
		color: var(--text-1);
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.dcp-group:not([data-open]) .dcp-group__label {
		color: var(--text-3);
	}
	.dcp-group:hover,
	.dcp-group:not([data-open]):hover .dcp-group__label {
		color: var(--text-strong);
	}
	.dcp-group:focus-visible,
	.dcp-point__btn:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
	.dcp-group__label {
		padding-inline: var(--space-3) var(--space-2);
		font-size: var(--text-xs);
	}
	.dcp-group__count,
	.dcp-none {
		grid-column: 2 / -1;
		padding-inline: var(--space-2);
		color: var(--text-3);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
	}
	.dcp-data {
		border-bottom: var(--hairline) solid var(--border-subtle);
		cursor: pointer;
	}
	.dcp-data:hover {
		background: var(--surface-2);
	}
	.dcp-data--open,
	.dcp-data--open:hover {
		background: var(--funk-cyan-dim);
	}
	.dcp-point {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
		min-height: var(--control-h);
		padding-right: var(--space-2);
		font-size: var(--text-sm);
	}
	.dcp-point__btn {
		flex: 0 1 auto;
		min-width: 0;
		min-height: var(--control-h);
		/* Room for the focus ring after the name, taken back from the gap to the next mark. */
		margin-right: calc(-1 * var(--space-2));
		padding: 0 var(--space-2) 0 var(--space-3);
		border: 0;
		background: transparent;
		color: inherit;
		font: inherit;
		line-height: 1.2;
		text-align: left;
		overflow-wrap: anywhere;
		cursor: pointer;
	}
	.dcp-data--open .dcp-point__name {
		color: var(--funk-cyan);
	}
	.dcp-mark,
	.dcp-answerer {
		flex: none;
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.dcp-mark--findings {
		color: var(--status-warning-fg);
	}
	.dcp-answerer {
		margin-left: auto;
	}
</style>
