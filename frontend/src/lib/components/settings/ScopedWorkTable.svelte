<script lang="ts">
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import type { ActorProblem, ActorWork } from '$lib/api/capabilities';
	import { formatCount, formatTimeSpent } from '$lib/time';
	import { formatAge } from './capabilityJobs';
	import { leaseJobName } from './leaseJobNames';

	interface Props {
		work: ActorWork[];
	}

	const { work }: Props = $props();

	const NO_SCHEDULED_NAMES: ReadonlyMap<string, string> = new Map();

	const COLUMNS: DataTableColumn[] = [
		{ key: 'actor', label: 'Actor' },
		{ key: 'ready', label: 'Ready', align: 'end' },
		{ key: 'oldest_ready', label: 'Oldest ready', align: 'end' },
		{ key: 'running', label: 'Running', align: 'end' },
		{ key: 'refused', label: 'Refused', align: 'end' },
		{ key: 'waiting', label: 'Waiting', align: 'end' },
		{ key: 'scheduled', label: 'Scheduled', align: 'end' },
		{
			key: 'left_out',
			label: 'Left out',
			align: 'end',
			tooltip: 'Sessions the actor never takes, such as print sessions or a day without activity.'
		},
		{
			key: 'off',
			label: 'Off',
			align: 'end',
			tooltip: 'Switched off, or the only machine that can do it is down.'
		},
		{ key: 'failed', label: 'Failed', align: 'end' },
		{
			key: 'repeated_calls',
			label: 'Repeated calls',
			align: 'end',
			tooltip:
				'Calls that asked again what was already answered, of all calls in the last 24 hours.'
		},
		{
			key: 'p95',
			label: 'p95',
			align: 'end',
			tooltip: '95 of 100 results came within this time after the change, last 24 hours.'
		}
	];

	interface Figure {
		key: string;
		text: string;
		/** A zero or an unknown value steps back so the other figures stand out. */
		quiet: boolean;
	}

	function count(key: string, value: number | null): Figure {
		return { key, text: formatCount(value), quiet: !value };
	}

	/** One figure per column after the actor, in the order of `COLUMNS`. */
	function figures(a: ActorWork): Figure[] {
		return [
			count('ready', a.ready),
			{
				key: 'oldest_ready',
				text: a.oldest_ready_secs === null ? '—' : formatAge(a.oldest_ready_secs),
				quiet: a.oldest_ready_secs === null
			},
			count('running', a.running),
			count('refused', a.refused),
			count('waiting', a.waiting),
			count('scheduled', a.scheduled),
			count('left_out', a.left_out),
			count('off', a.off),
			count('failed', a.failed),
			{
				key: 'repeated_calls',
				text: `${formatCount(a.repeated_calls)} of ${formatCount(a.calls)}`,
				quiet: a.repeated_calls === 0
			},
			{
				key: 'p95',
				text: a.p95_secs === null ? '—' : formatTimeSpent(a.p95_secs),
				quiet: a.p95_secs === null
			}
		];
	}

	function problemWords(a: ActorWork, problem: ActorProblem): string {
		switch (problem) {
			case 'ready_not_taken':
				return `ready for ${formatAge(a.oldest_ready_secs ?? 0)} and not taken`;
			case 'held_too_long':
				return `refused or waiting for ${formatAge(a.oldest_held_secs ?? 0)}`;
			case 'keeps_failing':
				return `failed ${a.most_attempts ?? 0} times`;
			case 'repeats_calls':
				return 'asks the same again';
			case 'stores_nothing':
				return 'stores nothing';
			default:
				return String(problem).replace(/_/g, ' ');
		}
	}
</script>

<div class="sw" data-slot="scoped-work-table">
	<DataTable label="Work per session" columns={COLUMNS}>
		{#each work as a (a.actor)}
			{@const problem = a.problems.length > 0}
			<tbody class="sw-actor" data-actor={a.actor} data-problem={problem ? '' : undefined}>
				<DataTableRow>
					<th class="sw-head" scope="rowgroup" colspan={COLUMNS.length}>
						<span data-slot="actor-name">{leaseJobName(a.actor, NO_SCHEDULED_NAMES)}</span>
						{#if problem}
							<span class="sw-problem">
								{a.problems.map((p) => problemWords(a, p)).join(' · ')}
							</span>
						{/if}
					</th>
				</DataTableRow>
				<DataTableRow>
					<DataTableCell />
					{#each figures(a) as figure (figure.key)}
						<DataTableCell
							align="end"
							mono
							wrap={false}
							tone={figure.quiet ? 'quiet' : undefined}
							data-figure={figure.key}
						>
							{figure.text}
						</DataTableCell>
					{/each}
				</DataTableRow>
			</tbody>
		{/each}
	</DataTable>
</div>

<style>
	.sw {
		margin-top: var(--space-1);
	}
	/* Twelve columns in the settings page's width: headers of two words wrap, cells sit closer. */
	.sw :global(thead .dt-th) {
		white-space: normal;
	}
	.sw :global(thead th),
	.sw-actor :global(td) {
		padding-inline: var(--space-2);
	}
	/* Capitals and old-style digits would misspell the one header that is a symbol. */
	.sw :global(thead th:last-child) {
		font-family: var(--font-mono, monospace);
		text-transform: none;
		letter-spacing: normal;
	}
	/* The icon's hit area ends at the table's edge, so it adds no scroll width. */
	.sw :global(thead th:last-child .dt-help)::after {
		right: calc(-1 * var(--space-2));
	}
	.sw-actor :global(td) {
		padding-block: 0 var(--space-2);
		white-space: nowrap;
	}
	.sw-actor:last-child :global(td) {
		border-bottom: 0;
	}
	/* The two lines of one actor highlight together. */
	.sw-actor:hover :global(tr) {
		background: var(--surface-2);
	}
	.sw-head {
		padding: var(--space-2) var(--space-2) 0;
		text-align: left;
		font-size: var(--text-sm);
		font-weight: var(--weight-medium);
		color: var(--text-1);
	}
	.sw-problem {
		margin-left: var(--space-2);
	}
	.sw-actor[data-problem] .sw-head {
		color: var(--status-warning-fg);
	}
</style>
