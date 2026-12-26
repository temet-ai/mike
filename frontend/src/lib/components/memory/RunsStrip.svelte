<script lang="ts">
	import {
		RUN_STRIP_KINDS,
		type ConsolidationRun,
		type RunStripKind
	} from '$lib/api/memoryDecisions';
	import { formatRelative, formatClockAbsolute } from '$lib/time';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';

	interface Props {
		runs: ConsolidationRun[];
		/** When the nightly work is next due, as the machine that runs it answered. */
		nextNightlyAt: string | null;
		now: number;
	}

	let { runs, nextNightlyAt, now }: Props = $props();

	const KIND_LABELS: Record<RunStripKind, string> = {
		session: 'Last session run',
		upkeep: 'Last nightly upkeep',
		gc: 'Last GC pass'
	};

	function mostRecent(kind: RunStripKind): ConsolidationRun | null {
		return runs.find((r) => r.kind === kind) ?? null;
	}

	const stripItems = $derived(
		RUN_STRIP_KINDS.map((kind) => ({ kind, label: KIND_LABELS[kind], run: mostRecent(kind) }))
	);

	function statusTone(
		status: ConsolidationRun['status']
	): 'active' | 'warning' | 'error' | 'muted' {
		if (status === 'completed') return 'active';
		if (status === 'failed') return 'error';
		if (status === 'partial') return 'warning';
		return 'muted';
	}
</script>

<div
	class="rs-strip"
	data-design="funk"
	data-augmented-ui="tl-clip br-clip border"
	aria-label="Consolidation run status"
>
	{#each stripItems as item (item.kind)}
		<div class="rs-item">
			<span class="rs-item__label">{item.label}</span>
			<span class="rs-item__value">
				{#if item.run}
					{@const { status, error } = item.run}
					{#if error}
						<Tooltip text={error}>
							{#snippet child({ props })}
								<button
									type="button"
									{...props}
									class="badge-nx badge-{statusTone(status)} rs-item__why"
									aria-label="{status}: {error}"
								>
									{status}
								</button>
							{/snippet}
						</Tooltip>
					{:else}
						<span class="badge-nx badge-{statusTone(status)}">{status}</span>
					{/if}
					<span
						class="rs-item__when font-mono text-micro tabular-nums"
						title={formatClockAbsolute(item.run.started_at)}
					>
						{formatRelative(item.run.started_at, now)}
					</span>
				{:else}
					<span class="rs-item__none">never run</span>
				{/if}
			</span>
		</div>
	{/each}
	{#if nextNightlyAt}
		<div class="rs-item">
			<span class="rs-item__label">Next nightly (expected)</span>
			<span class="rs-item__value">
				<span class="rs-item__when font-mono text-micro tabular-nums" title={nextNightlyAt}>
					{formatClockAbsolute(nextNightlyAt)}
				</span>
			</span>
		</div>
	{/if}
</div>

<style>
	.rs-strip {
		--edge: var(--edge-sm);
		--aug-tl: var(--edge);
		--aug-br: var(--edge);
		--aug-border-all: var(--hairline);
		--aug-border-bg: var(--edge-line);
		background: var(--edge-surface);
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
		gap: var(--space-4) var(--space-5);
		padding: var(--edge-pad, calc(var(--edge) + var(--space-1)));
	}

	.rs-item {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}

	/* As tall as a badge, so a cell without one keeps its text on the same line as the rest. */
	.rs-item__value {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		min-block-size: 18px;
	}

	.rs-item__label {
		font-size: var(--text-label);
		color: var(--text-3);
		text-transform: uppercase;
		letter-spacing: var(--track-display);
	}

	.rs-item__why {
		cursor: help;
	}
	.rs-item__why:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}

	.rs-item__when {
		color: var(--text-1);
	}

	.rs-item__none {
		font-size: var(--text-xs);
		color: var(--text-faint);
		font-style: italic;
	}
</style>
