<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { runReportHref } from '$lib/api/scheduledJobs';
	import type { RepeatedFailure } from '$lib/api/state';
	import * as DataTable from '$lib/components/ui/data-table';
	import { resolveStatic } from '$lib/resolveHref';
	import { formatClockAbsolute, formatCount } from '$lib/time';
	import { failureLines, type FailureLine, type FailureRow } from './failing';

	interface Props {
		rows: FailureRow[];
	}

	const { rows }: Props = $props();

	const COLUMNS: DataTable.DataTableColumn[] = [
		{ key: 'name', label: 'Job or worker', width: '14rem' },
		{
			key: 'times',
			label: 'In a row',
			align: 'end',
			width: '6.5rem',
			tooltip: 'How many runs in a row failed for this reason.'
		},
		{ key: 'since', label: 'Since', width: '8rem' },
		{ key: 'latest', label: 'Latest', width: '8rem' },
		{ key: 'reason', label: 'Reason' }
	];

	/** The row the page's address names. */
	let target = $state('');
	/** The last address scrolled to, so a poll never scrolls the page again. */
	let scrolledTo = '';

	const targetShown = $derived(rows.some(({ failure }) => failure.anchor === target));

	const time = (iso: string | null): string => formatClockAbsolute(iso) || '—';

	function lead(line: FailureLine): string {
		const parts = [
			line.pass,
			line.times === null ? 'latest failure, for another reason' : null,
			line.ended ? `ended with ${line.ended}` : null
		];
		const words = parts.filter((part) => part !== null).join(', ');
		return words.charAt(0).toUpperCase() + words.slice(1);
	}

	const machine = ({ machine_name, machine_uuid }: RepeatedFailure): string | null =>
		machine_name ?? machine_uuid;

	function where(failure: RepeatedFailure): string {
		const on = machine(failure);
		return on === null ? failure.kind : `${failure.kind} on ${on}`;
	}

	function readHash(): void {
		target = decodeURIComponent(window.location.hash.slice(1));
		scrolledTo = '';
	}

	// The rows arrive after the address, so the browser finds nothing to scroll to by itself.
	$effect(() => {
		if (!targetShown || scrolledTo === target) return;
		const anchor = target;
		scrolledTo = anchor;
		void tick().then(() => document.getElementById(anchor)?.scrollIntoView({ block: 'center' }));
	});

	onMount(() => {
		readHash();
		window.addEventListener('hashchange', readHash);
		return () => window.removeEventListener('hashchange', readHash);
	});
</script>

{#snippet reasons(line: FailureLine)}
	{#if lead(line)}<p class="kf-lead">{lead(line)}</p>{/if}
	{#if line.texts.length === 1}
		<p class="kf-text">{line.texts[0]}</p>
	{:else}
		<ul class="kf-texts">
			{#each line.texts as text, i (i)}<li class="kf-text">{text}</li>{/each}
		</ul>
	{/if}
{/snippet}

{#snippet report(failure: RepeatedFailure)}
	{#if failure.report}
		<p class="kf-report">
			<a
				class="kf-link"
				href={runReportHref(failure.report.run_id)}
				target="_blank"
				rel="external noopener noreferrer"
			>
				Open the report of {time(failure.report.finished_at)}
			</a>
		</p>
	{:else if failure.report_path}
		<p class="kf-report">
			Report: <code class="kf-path">{failure.report_path}</code>{machine(failure)
				? ` on ${machine(failure)}`
				: ''}. The next run keeps its report.
		</p>
	{/if}
{/snippet}

<DataTable.DataTable label="Keeps failing" columns={COLUMNS}>
	{#each rows as { failure, failing } (failure.anchor)}
		{@const lines = failureLines(failure)}
		{@const linked = failure.anchor === target}
		<tbody
			id={failure.anchor}
			class="kf-row"
			data-slot="keeps-failing-row"
			data-linked={linked ? '' : undefined}
			data-ended={failing ? undefined : ''}
			aria-current={linked ? 'true' : undefined}
		>
			{#each lines as line, i (i)}
				<DataTable.DataTableRow>
					{#if i === 0}
						<DataTable.DataTableCell rowspan={lines.length}>
							<span class="entity-name kf-name">{failure.name}</span>
							<div class="kf-dim">{where(failure)}{failing ? '' : ', recovered'}</div>
							{#if failure.kind === 'job'}
								<a class="kf-link kf-schedule" href={resolveStatic('/#scheduled-jobs')}>
									Open scheduled jobs
								</a>
							{/if}
						</DataTable.DataTableCell>
					{/if}
					<DataTable.DataTableCell
						align="end"
						mono
						tone={line.times === null ? 'quiet' : undefined}
					>
						{line.times === null ? '—' : formatCount(line.times)}
					</DataTable.DataTableCell>
					<DataTable.DataTableCell mono tone={line.since === null ? 'quiet' : undefined}>
						{time(line.since)}
					</DataTable.DataTableCell>
					<DataTable.DataTableCell mono>{time(line.last_at)}</DataTable.DataTableCell>
					<DataTable.DataTableCell>
						{@render reasons(line)}
						{#if i === lines.length - 1}{@render report(failure)}{/if}
					</DataTable.DataTableCell>
				</DataTable.DataTableRow>
			{/each}
		</tbody>
	{/each}
</DataTable.DataTable>

<style>
	.kf-row {
		scroll-margin-top: var(--space-6);
	}
	/* The lines of one failure light up together, not one at a time. */
	.kf-row:hover,
	.kf-row :global(.dt-row:hover) {
		background: var(--surface-2);
	}
	.kf-row[data-linked],
	.kf-row[data-linked] :global(.dt-row:hover) {
		background: var(--interactive-active-bg);
	}
	.kf-name {
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	.kf-row[data-linked] .kf-name {
		color: var(--interactive-active-fg);
	}
	.kf-row[data-ended] .kf-name {
		color: var(--text-2);
	}
	.kf-dim {
		color: var(--text-3);
	}
	.kf-lead,
	.kf-text,
	.kf-report,
	.kf-texts {
		margin: 0;
	}
	.kf-lead {
		color: var(--text-2);
	}
	.kf-text {
		color: var(--text-strong);
		font-family: var(--font-mono, monospace);
		overflow-wrap: anywhere;
		white-space: pre-wrap;
	}
	.kf-texts {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: 0;
		list-style: none;
	}
	.kf-report {
		margin-top: var(--space-2);
		color: var(--text-2);
	}
	.kf-path {
		color: var(--text-1);
		font-family: var(--font-mono, monospace);
	}
	.kf-schedule {
		display: inline-block;
		margin-top: var(--space-2);
	}
	.kf-link {
		color: var(--text-1);
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.kf-link:hover {
		color: var(--text-strong);
	}
	.kf-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
</style>
