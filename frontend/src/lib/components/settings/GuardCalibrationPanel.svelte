<script lang="ts">
	import { onMount } from 'svelte';
	import { candidateRows, getCalibration } from '$lib/api/crossSession';
	import type { CalibrationResponse } from '$lib/api/crossSession';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import SettingsSection from './SettingsSection.svelte';
	import { calibrationLines, sast } from './guardCalibration';

	let data = $state<CalibrationResponse | null>(null);
	let loadError = $state<string | null>(null);

	function load(): void {
		getCalibration()
			.then((d) => {
				data = d;
				loadError = null;
			})
			.catch((e: unknown) => {
				loadError = e instanceof Error ? e.message : String(e);
			});
	}

	onMount(load);

	// A question with its own candidate row above is not repeated from the block.
	const lines = $derived(
		data?.block_if_live
			? calibrationLines(data.block_if_live).filter(
					(line) => !candidateRows(data!).some((row) => row.question === line.question)
				)
			: []
	);
</script>

<SettingsSection
	title="Guard calibration"
	id="guard-calibration"
	testId="guard-calibration"
	help="How often each guard question's candidates were confirmed once labelled, from the latest rollup. A question needs enough labelled candidates before its threshold is set from them."
>
	{#snippet action()}
		{#if data}
			<span class="gc-meta" data-calibration-modes>
				blocks {data.snapshot.settings.input_mode} · thresholds {data.snapshot.settings
					.threshold_mode} · {data.snapshot.rollup
					? `rollup ${sast(data.snapshot.rollup.finished_at)}`
					: 'no rollup yet'}
			</span>
		{/if}
	{/snippet}
	{#if loadError}
		<div class="gc-pad">
			<LoadErrorBanner title="Could not load calibration" detail={loadError} onRetry={load} />
		</div>
	{:else if data}
		{#each candidateRows(data) as row, i (i)}
			<p class="gc-row" data-calibration-row={`${row.question}:${row.scope_kind}`}>
				<span class="gc-question">{row.question}</span>
				<span class="gc-scope">{row.scope_kind}</span>
				<span class="gc-value">
					confirmed {row.k} of {row.n}{row.ci_low !== null && row.ci_high !== null
						? ` (95% CI ${row.ci_low.toFixed(2)}-${row.ci_high.toFixed(2)})`
						: ''}
				</span>
			</p>
		{/each}
		{#each data.snapshot.thresholds as t (t.id)}
			<p class="gc-row" data-threshold-row={t.id}>
				<span class="gc-question">{t.question}</span>
				<span class="gc-scope">{t.scope}</span>
				<span class="gc-value">threshold {t.applied_threshold} since {sast(t.computed_at)}</span>
			</p>
		{/each}
		{#each lines as line (line.question + line.scope)}
			<p class="gc-row" data-calibration-block>
				<span class="gc-question">{line.question}</span>
				<span class="gc-scope">{line.scope}</span>
				<span class="gc-value">{line.value}</span>
			</p>
		{/each}
	{/if}
</SettingsSection>

<style>
	.gc-pad {
		padding: var(--space-3) calc(var(--edge-md) + var(--space-2));
	}
	.gc-meta {
		font-family: var(--font-mono);
		font-size: var(--text-sm);
		color: var(--text-3);
	}
	.gc-row {
		display: grid;
		grid-template-columns: minmax(10rem, 14rem) minmax(7rem, 10rem) minmax(0, 1fr);
		align-items: baseline;
		gap: 12px;
		margin: 0;
		padding: 10px 20px;
		border-bottom: 1px solid var(--border-subtle);
		font-family: var(--font-mono);
		font-size: var(--text-sm);
		line-height: 1.5;
		color: var(--text-2);
	}
	.gc-row:last-child {
		border-bottom: none;
	}
	.gc-question {
		font-size: 13px;
		font-weight: 600;
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	.gc-scope {
		color: var(--text-3);
	}
	.gc-value {
		overflow-wrap: anywhere;
	}
</style>
