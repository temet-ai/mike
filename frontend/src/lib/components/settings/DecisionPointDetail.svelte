<script lang="ts">
	import {
		modeIsSetting,
		type DecisionMode,
		type DecisionPointRow,
		type LessonHoldsWeek
	} from '$lib/api/decisions';
	import { rowLabel, windowFacts } from '$lib/decisions/calibration';
	import { moveLines } from '$lib/decisions/moves';
	import { detailLines } from '$lib/decisions/weekly';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import { RateCell } from '$lib/components/ui/rate-cell';
	import { Select, type SelectOption } from '$lib/components/ui/select';

	/** The opened row of the decision points table: its lines stand in the table's own week columns. */
	interface Props {
		row: DecisionPointRow;
		weeks: string[];
		holds: LessonHoldsWeek[];
		windowDays: number;
		saving?: boolean;
		error?: string | null;
		onModeChange?: (point: string, mode: DecisionMode) => void;
	}

	const {
		row,
		weeks,
		holds,
		windowDays,
		saving = false,
		error = null,
		onModeChange
	}: Props = $props();

	const MODE_OPTIONS: SelectOption[] = [
		{ value: 'on', label: 'on' },
		{ value: 'shadow', label: 'shadow' },
		{ value: 'off', label: 'off' }
	];

	/** What the select shows. A refused save falls back to the mode still in force. */
	let mode = $derived.by(() => {
		void error;
		return row.mode === 'off' || row.mode === 'shadow' ? row.mode : 'on';
	}) as string;
	const lines = $derived(detailLines(row, weeks, holds));
	const moves = $derived(moveLines(row.moves ?? []));
	const facts = $derived(row.score === null ? [] : windowFacts(row.score));
</script>

{#snippet named(text: string, tip: string | undefined)}
	{#if tip}
		<Tooltip text={tip}>
			{#snippet child({ props })}
				<span class="dpd-tip" {...props}>{text}</span>
			{/snippet}
		</Tooltip>
	{:else}
		{text}
	{/if}
{/snippet}

<div class="dpd" role="presentation" data-point-detail={row.point}>
	{#if error !== null}
		<div role="row">
			<div role="cell" class="dpd-error" aria-colspan={weeks.length + 1}>
				<span role="alert">Could not save the mode of {rowLabel(row)}: {error}</span>
			</div>
		</div>
	{/if}

	{#if row.label !== null}
		<div class="dpd-line dpd-grid" role="row">
			<span class="dpd-label" role="rowheader">Mode</span>
			{#if modeIsSetting(row)}
				<span class="dpd-mode" role="cell" aria-colspan={2}>
					<Select
						aria-label="{rowLabel(row)} mode"
						bind:value={mode}
						options={MODE_OPTIONS}
						disabled={saving}
						data-invalid={error !== null ? '' : undefined}
						onchange={(event) =>
							onModeChange?.(
								row.point,
								(event.currentTarget as HTMLSelectElement).value as DecisionMode
							)}
					/>
				</span>
			{:else}
				<span class="dpd-fleet" role="cell" aria-colspan={weeks.length}>set per fleet</span>
			{/if}
		</div>
	{/if}

	{#each moves as move (move.key)}
		<div role="row">
			<div role="cell" class="dpd-window dpd-move" aria-colspan={weeks.length + 1}>
				<p>{move.what}</p>
				{#if move.facts.length > 0}
					<dl class="dpd-facts">
						{#each move.facts as fact (fact.label)}
							<div>
								<dt>{fact.label}</dt>
								<dd>{fact.value}</dd>
							</div>
						{/each}
					</dl>
				{/if}
				<p>
					{#if move.source.href !== null}
						<a
							class="dpd-link"
							href={move.source.href}
							target="_blank"
							rel="external noopener noreferrer"
						>
							{move.source.text}
						</a>
					{:else}
						{move.source.text}
					{/if}
				</p>
			</div>
		</div>
	{/each}

	{#each lines as line (line.key)}
		<div class="dpd-line" role="presentation" data-line={line.key}>
			{#each line.rows as cells, i (cells.answerer?.id ?? '')}
				<div class="dpd-grid" role="row">
					<span class="dpd-label" role="rowheader">
						{#if i === 0}
							<span>{@render named(line.label, line.tip)}</span>
						{:else}
							<span class="sr-only">{line.label}</span>
						{/if}
						{#if cells.answerer !== null}
							<span class="dpd-answerer" title={cells.answerer.id}>{cells.answerer.name}</span>
						{/if}
					</span>
					{#if line.kind === 'rate'}
						{#each line.rows[i]?.cells ?? [] as cell, w (weeks[w])}
							<RateCell {...cell} role="cell" />
						{/each}
					{:else}
						{#each line.rows[i]?.cells ?? [] as cell, w (weeks[w])}
							<span class="dpd-num" role="cell">{cell}</span>
						{/each}
					{/if}
				</div>
			{/each}
		</div>
	{/each}

	<div role="row">
		<div role="cell" class="dpd-window" aria-colspan={weeks.length + 1}>
			{#if row.score === null}
				<p class="dpd-quiet">No calls in the last {windowDays} days</p>
			{:else}
				<p class="dpd-quiet">Last {windowDays} days</p>
				<dl class="dpd-facts">
					{#each facts as fact (fact.label)}
						<div>
							<dt>{@render named(fact.label, fact.tip)}</dt>
							<dd>{fact.value}</dd>
						</div>
					{/each}
				</dl>
				{#each row.score.findings as finding (finding)}
					<p class="dpd-finding">{finding}</p>
				{/each}
			{/if}
		</div>
	</div>
</div>

<style>
	.dpd {
		border-bottom: var(--hairline) solid var(--border-subtle);
		background: var(--surface-bg);
		color: var(--text-1);
		font-size: var(--text-xs);
	}
	/* --dcp-cols comes from the table, so the lines stand exactly under its week columns. */
	.dpd-grid {
		display: grid;
		grid-template-columns: var(--dcp-cols);
		align-items: center;
	}
	.dpd-line {
		border-bottom: var(--hairline) solid var(--border-subtle);
	}
	.dpd-label {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
		min-height: var(--control-h);
		padding-inline: var(--space-5) var(--space-2);
		color: var(--text-2);
	}
	.dpd-tip {
		cursor: help;
	}
	.dpd-answerer {
		flex: none;
		margin-left: auto;
		color: var(--text-3);
	}
	.dpd-num {
		padding-inline: var(--space-2);
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		text-align: right;
		white-space: nowrap;
	}
	.dpd-mode {
		--control-h: var(--space-5);
		grid-column: 2 / span 2;
		padding-inline: var(--space-2);
	}
	.dpd-mode :global(.sel__frame:has(select[data-invalid])) {
		--edge-line: var(--status-danger-border);
	}
	.dpd-fleet {
		grid-column: 2 / -1;
		padding-inline: var(--space-2);
		color: var(--text-3);
		font-family: var(--font-mono);
	}
	.dpd-error {
		padding: var(--space-2) var(--space-5);
		border-bottom: var(--hairline) solid var(--border-subtle);
		color: var(--status-danger-fg);
		font-size: var(--text-sm);
		overflow-wrap: anywhere;
	}
	.dpd-window {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-5);
		overflow-wrap: anywhere;
	}
	.dpd-move {
		border-bottom: var(--hairline) solid var(--border-subtle);
	}
	.dpd-move .dpd-facts > div {
		flex-grow: 0;
	}
	.dpd-link {
		color: var(--interactive-active-fg);
		text-decoration: underline;
		text-underline-offset: 2px;
		white-space: nowrap;
	}
	.dpd-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.dpd-window p {
		margin: 0;
	}
	.dpd-quiet {
		color: var(--text-3);
	}
	.dpd-facts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3) var(--space-4);
		margin: 0;
	}
	.dpd-facts > div {
		flex: 1 0 auto;
	}
	.dpd-facts dt {
		color: var(--text-2);
	}
	.dpd-facts dd {
		margin: 0;
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
	}
	.dpd-finding {
		color: var(--status-warning-fg);
		font-size: var(--text-sm);
	}
</style>
