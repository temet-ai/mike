<script lang="ts">
	import { onMount } from 'svelte';
	import { listProjects } from '$lib/api';
	import { candidateRows, getCalibration } from '$lib/api/crossSession';
	import type { CalibrationResponse } from '$lib/api/crossSession';
	import { projectDisplayName } from '$lib/components/filter/WorkbenchProjectPicker.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import SettingsSection from './SettingsSection.svelte';
	import { formatSastStamp } from '$lib/time';
	import {
		QUESTION_ORDER,
		calibrationLines,
		confirmedText,
		questionName,
		sharedRates
	} from './guardCalibration';

	/** One line under a question: who it is about, and what the labels say. */
	interface Entry {
		key: string;
		scope: string;
		scopeTip?: string;
		value: string;
		sort: number;
		/** Labelled and confirmed counts of a project line, which the fold sums. */
		project?: { k: number; n: number };
	}

	/** A project with fewer labels than this folds into one line under its question. */
	const MIN_PROJECT_LABELS = 5;

	let data = $state<CalibrationResponse | null>(null);
	let loadError = $state<string | null>(null);
	let projectNames = $state<Record<number, string>>({});

	/** A machine's own pseudo-project is `machine:<uuid>`; it reads as the machine's first eight characters. */
	function nameOf(p: Parameters<typeof projectDisplayName>[0]): string {
		const name = projectDisplayName(p);
		return name.startsWith('machine:') ? `Machine ${name.slice(8, 16)}` : name;
	}

	function load(): void {
		getCalibration()
			.then((d) => {
				data = d;
				loadError = null;
			})
			.catch((e: unknown) => {
				loadError = e instanceof Error ? e.message : String(e);
			});
		listProjects()
			.then((projects) => {
				projectNames = Object.fromEntries(projects.map((p) => [p.project_id, nameOf(p)]));
			})
			.catch(() => {
				// Without the project list a project line names itself by its id in the tooltip only.
			});
	}

	onMount(load);

	const lines = $derived(data?.block_if_live ? calibrationLines(data.block_if_live) : []);
	const rates = $derived(sharedRates(lines));

	function scopeName(scope: string): string {
		return scope === 'global' || scope === 'all projects' ? 'All projects' : scope;
	}

	function entriesFor(d: CalibrationResponse, question: string): Entry[] {
		const out: Entry[] = [];
		const line = lines.find((l) => l.question === question && l.scope === 'all projects');
		const rows = candidateRows(d).filter((r) => r.question === question);
		for (const row of rows) {
			const isProject = row.scope_kind === 'project';
			const id = row.project_id ?? null;
			const name = isProject
				? ((id !== null ? projectNames[id] : undefined) ?? 'Unlisted project')
				: 'All projects';
			const needs = !isProject && line?.tooFew ? ` · needs ${line.tooFew.need} labels` : '';
			out.push({
				key: `${row.scope_kind}:${id ?? 'all'}`,
				scope: name,
				scopeTip: isProject && id !== null ? `Project id ${id}` : undefined,
				value: `${confirmedText(row)}${needs}`,
				sort: isProject ? 1000 - row.n : -1,
				project: isProject ? { k: row.k, n: row.n } : undefined
			});
		}
		if (!rows.some((r) => r.scope_kind !== 'project') && line) {
			out.push({
				key: 'all',
				scope: 'All projects',
				value: line.tooFew
					? line.tooFew.have === 0
						? `no labels yet, needs ${line.tooFew.need}`
						: `${line.tooFew.have} of ${line.tooFew.need} labels needed`
					: line.result,
				sort: -1
			});
		}
		for (const t of d.snapshot.thresholds.filter((x) => x.question === question)) {
			out.push({
				key: `threshold:${t.id}`,
				scope: scopeName(t.scope),
				value: `threshold ${t.applied_threshold} since ${formatSastStamp(t.computed_at)}`,
				sort: -0.5
			});
		}
		return out.toSorted((a, b) => a.sort - b.sort);
	}

	const groups = $derived.by(() => {
		if (!data) return [];
		const d = data;
		const asked = new Set<string>([
			...candidateRows(d).map((r) => r.question ?? ''),
			...lines.map((l) => l.question),
			...d.snapshot.thresholds.map((t) => t.question)
		]);
		const order = [...QUESTION_ORDER, ...[...asked].filter((q) => !QUESTION_ORDER.includes(q))];
		return order
			.filter((q) => asked.has(q))
			.map((question) => {
				const all = entriesFor(d, question);
				const folded = all.filter((e) => e.project && e.project.n < MIN_PROJECT_LABELS);
				return {
					question,
					entries: all.filter((e) => !folded.includes(e)),
					folded,
					foldText: foldText(folded)
				};
			})
			.filter((g) => g.entries.length > 0 || g.folded.length > 0);
	});

	function foldText(folded: Entry[]): string {
		const k = folded.reduce((sum, e) => sum + (e.project?.k ?? 0), 0);
		const n = folded.reduce((sum, e) => sum + (e.project?.n ?? 0), 0);
		const word = folded.length === 1 ? 'project' : 'projects';
		return `${folded.length} more ${word} · ${k} of ${n} confirmed`;
	}

	let foldOpen = $state<Record<string, boolean>>({});

	function meta(d: CalibrationResponse): string {
		const { input_mode, threshold_mode, calibration_min_labelled } = d.snapshot.settings;
		return [
			input_mode === 'live' ? 'Used by the guard' : 'Not used by the guard',
			threshold_mode === 'apply'
				? `thresholds set from labels, ${calibration_min_labelled} labels needed per question`
				: 'thresholds fixed',
			d.snapshot.rollup
				? `last rollup ${formatSastStamp(d.snapshot.rollup.finished_at)}`
				: 'no rollup yet'
		].join(' · ');
	}
</script>

{#snippet rows(question: string, list: Entry[])}
	{#each list as entry (entry.key)}
		<p class="gc-row" data-calibration-row={`${question}:${entry.key}`}>
			{#if entry.scopeTip}
				<Tooltip text={entry.scopeTip}>
					{#snippet child({ props })}
						<span class="gc-scope" {...props}>{entry.scope}</span>
					{/snippet}
				</Tooltip>
			{:else}
				<span class="gc-scope">{entry.scope}</span>
			{/if}
			<span class="gc-value">{entry.value}</span>
		</p>
	{/each}
{/snippet}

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
		{#each groups as group (group.question)}
			{@const open = foldOpen[group.question] === true}
			<div class="gc-group" data-calibration-group={group.question}>
				<Tooltip text={group.question}>
					{#snippet child({ props })}
						<h3 class="gc-question" {...props}>{questionName(group.question)}</h3>
					{/snippet}
				</Tooltip>
				{@render rows(group.question, group.entries)}
				{#if group.folded.length > 0}
					<button
						type="button"
						class="gc-fold"
						aria-expanded={open}
						onclick={() => (foldOpen[group.question] = !open)}
					>
						<DisclosureMarker {open} size={12} />
						{group.foldText}
					</button>
					{#if open}
						{@render rows(group.question, group.folded)}
					{/if}
				{/if}
			</div>
		{/each}
		{#if rates}
			<p class="gc-rates" data-calibration-block>
				{rates}
			</p>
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
	.gc-group {
		display: flex;
		flex-direction: column;
		gap: 2px;
		padding: 10px 20px;
		border-bottom: 1px solid var(--border-subtle);
		font-family: var(--font-mono);
		font-size: var(--text-sm);
		line-height: 1.5;
		color: var(--text-2);
	}
	.gc-question {
		margin: 0 0 2px;
		font-family: inherit;
		font-size: var(--text-sm);
		font-weight: 600;
		color: var(--text-strong);
		cursor: help;
	}
	.gc-row {
		display: grid;
		grid-template-columns: minmax(9rem, 14rem) minmax(0, 1fr);
		align-items: baseline;
		gap: 12px;
		margin: 0;
	}
	.gc-fold {
		display: inline-flex;
		align-items: baseline;
		gap: var(--space-1);
		align-self: flex-start;
		padding: 0;
		border: 0;
		background: transparent;
		font: inherit;
		color: var(--text-3);
		cursor: pointer;
	}
	.gc-fold:hover {
		color: var(--text-strong);
	}
	.gc-fold:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.gc-scope {
		color: var(--text-3);
	}
	.gc-value {
		overflow-wrap: anywhere;
	}
	.gc-rates {
		margin: 0;
		padding: 10px 20px;
		font-family: var(--font-mono);
		font-size: var(--text-sm);
		color: var(--text-3);
	}
</style>
