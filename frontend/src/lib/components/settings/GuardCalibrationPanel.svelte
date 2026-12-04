<script lang="ts">
	import { onMount } from 'svelte';
	import { candidateRows, getCalibration } from '$lib/api/crossSession';
	import type { CalibrationResponse } from '$lib/api/crossSession';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import SettingsSection from './SettingsSection.svelte';
	import { formatSastStamp } from '$lib/time';
	import { calibrationLines, questionName, sharedByLines } from './guardCalibration';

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
	const shared = $derived(sharedByLines(lines));

	function meta(d: CalibrationResponse): string {
		const { input_mode, threshold_mode } = d.snapshot.settings;
		const labelled = shared?.value.replace(/ labelled$/, ' per question');
		return [
			input_mode === 'live' ? 'Used by the guard' : 'Not used by the guard',
			`${threshold_mode === 'apply' ? 'thresholds from your labels' : 'thresholds fixed'}${labelled ? `: ${labelled}` : ''}`,
			d.snapshot.rollup
				? `last rollup ${formatSastStamp(d.snapshot.rollup.finished_at)}`
				: 'no rollup yet',
			...(shared && shared.scope !== 'all projects' ? [shared.scope] : [])
		].join(' · ');
	}
</script>

<SettingsSection
	title="Guard calibration"
	id="guard-calibration"
	testId="guard-calibration"
	help="How often each guard question's candidates were confirmed once labelled, from the latest rollup. A question needs enough labelled candidates before its threshold is set from them."
>
	{#snippet action()}
		{#if data}
			<span class="gc-meta" data-calibration-modes>{meta(data)}</span>
		{/if}
	{/snippet}
	{#if loadError}
		<div class="gc-pad">
			<LoadErrorBanner title="Could not load calibration" detail={loadError} onRetry={load} />
		</div>
	{:else if data}
		{#each candidateRows(data) as row, i (i)}
			<p class="gc-row" data-calibration-row={`${row.question}:${row.scope_kind}`}>
				<span class="gc-question">{questionName(row.question)}</span>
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
				<span class="gc-question">{questionName(t.question)}</span>
				<span class="gc-scope">{t.scope}</span>
				<span class="gc-value">
					threshold {t.applied_threshold} since {formatSastStamp(t.computed_at)}
				</span>
			</p>
		{/each}
		{#if shared}
			<div class="gc-names" data-calibration-block>
				{#each lines as line (line.question + line.scope)}
					<span class="gc-question">{questionName(line.question)}</span>
				{/each}
			</div>
		{:else}
			{#each lines as line (line.question + line.scope)}
				<p class="gc-row" data-calibration-block>
					<span class="gc-question">{questionName(line.question)}</span>
					<span class="gc-scope">{line.scope}</span>
					<span class="gc-value">{line.value}</span>
				</p>
			{/each}
		{/if}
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
	.gc-names {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(22rem, 1fr));
		gap: 10px 20px;
		padding: 10px 20px;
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
