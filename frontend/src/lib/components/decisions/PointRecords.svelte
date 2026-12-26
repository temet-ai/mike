<script lang="ts">
	import { ListFilter } from '@lucide/svelte';
	import { resolve } from '$app/paths';
	import type { ResolvedPathname } from '$app/types';
	import type { RecordLine, RecordShow, WindowDays } from '$lib/api/decisions';
	import FilteredEmptyState from '$lib/components/shared/FilteredEmptyState.svelte';
	import { Button } from '$lib/components/ui/button';
	import { CountFilter } from '$lib/components/ui/count-filter';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import {
		formatCount,
		formatMoment,
		formatMs,
		formatProbability,
		windowLabel
	} from '$lib/decisions/format';
	import { SHOWS } from '$lib/decisions/links';
	import { answerWord, appliedWords, evidenceWords, outcomeWords } from '$lib/decisions/words';
	import SkeletonRows from './SkeletonRows.svelte';

	interface Props {
		/** Null until the first answer. */
		lines: RecordLine[] | null;
		show: RecordShow;
		days: WindowDays;
		/** Decisions recorded since the list was read. */
		newer?: number;
		hasMore?: boolean;
		busy?: boolean;
		loadingMore?: boolean;
		hrefOf: (id: number) => ResolvedPathname;
		onShow: (show: RecordShow) => void;
		onNewer: () => void;
		onMore: () => void;
	}

	const {
		lines,
		show,
		days,
		newer = 0,
		hasMore = false,
		busy = false,
		loadingMore = false,
		hrefOf,
		onShow,
		onNewer,
		onMore
	}: Props = $props();

	/** Nothing in these two lists has evidence, so the answer gets the room. */
	const withEvidence = $derived(show !== 'unlabelled' && show !== 'failed');
	const COLUMNS = $derived<DataTableColumn[]>([
		{ key: 'when', label: 'When', width: '130px' },
		{ key: 'answer', label: 'Answer' },
		{ key: 'applied', label: 'Applied', width: '130px' },
		...(withEvidence ? [{ key: 'evidence', label: 'Evidence', width: '230px' }] : []),
		{ key: 'time', label: 'Time', width: '90px', align: 'end' },
		{ key: 'session', label: 'Session', width: '228px' }
	]);
	const NOTES: Record<RecordShow, string> = {
		all: '',
		wrong:
			"Later proof or a later label disagrees. Labels by Jev and by mike's own model are left out.",
		failed: 'No usable answer came back.',
		unlabelled: 'Nothing later says whether these were right.'
	};
	const empty = $derived(
		{
			all: `No decisions in the last ${windowLabel(days)}.`,
			wrong: 'No decision has been called wrong.',
			failed: 'Every call got an answer.',
			unlabelled: 'Every decision has a label.'
		}[show]
	);
</script>

<div class="head">
	<CountFilter
		items={SHOWS}
		value={show}
		aria-label="Show"
		onValueChange={(value) => onShow(value as RecordShow)}
	/>
	<span class="note">{NOTES[show]}</span>
	{#if newer > 0}
		<Button variant="ghost" size="sm" onclick={onNewer}>{formatCount(newer)} newer</Button>
	{/if}
</div>
{#if lines !== null && lines.length === 0}
	<FilteredEmptyState icon={ListFilter} filtered={false} emptyText={empty} filteredText="" />
{:else}
	<DataTable
		label="Decisions"
		columns={COLUMNS}
		stickyTop="44px"
		class="records"
		data-quiet={busy && lines !== null ? '' : undefined}
		aria-busy={busy || lines === null}
	>
		{#if lines === null}
			<SkeletonRows columns={COLUMNS.length} />
		{:else}
			<tbody>
				{#each lines as line (line.id)}
					<DataTableRow class="records__row" data-record={line.id}>
						<DataTableCell>
							<a class="records__link" href={hrefOf(line.id)}>{formatMoment(line.at)}</a>
						</DataTableCell>
						<DataTableCell>
							{#if line.question_count > 1}
								{line.question_count} questions
							{:else if line.answer !== null && line.answer !== undefined}
								{answerWord(line.answer)}
								{#if typeof line.probability === 'number'}
									<span class="quiet">{formatProbability(line.probability)}</span>
								{/if}
							{:else}
								<span class="failure">{outcomeWords(line.outcome)}</span>
							{/if}
						</DataTableCell>
						<DataTableCell>{appliedWords(line.applied)}</DataTableCell>
						{#if withEvidence}
							<DataTableCell>
								{#if line.evidence}
									{evidenceWords(line.evidence)}
								{:else}
									<span class="sr-only">none</span>
								{/if}
							</DataTableCell>
						{/if}
						<DataTableCell align="end" mono>
							{#if typeof line.latency_ms === 'number'}
								{formatMs(line.latency_ms)}
							{:else}
								<span class="sr-only">none</span>
							{/if}
						</DataTableCell>
						<DataTableCell>
							{#if line.session}
								<a
									class="records__session"
									href={resolve('/sessions/[sessionId]', { sessionId: line.session.uuid })}
								>
									{line.session.title ?? line.session.uuid}
								</a>
							{:else}
								<span class="sr-only">none</span>
							{/if}
						</DataTableCell>
					</DataTableRow>
				{/each}
			</tbody>
		{/if}
	</DataTable>
	{#if hasMore}
		<div class="more">
			<Button variant="outline" onclick={onMore} disabled={loadingMore}>
				{loadingMore ? 'Loading' : 'Load more'}
			</Button>
		</div>
	{/if}
{/if}

<style>
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 44px;
		padding: 0 var(--space-3);
	}
	.note {
		margin-left: auto;
		color: var(--text-3);
		font-size: var(--text-xs);
		text-align: right;
	}
	:global(.records) {
		--dt-cell-x: var(--space-2);
		--dt-cell-y: 9px;
		--dt-edge-x: var(--space-3);
	}
	:global(.records[data-quiet] td) {
		color: var(--text-3);
	}
	:global(.records .records__row) {
		position: relative;
	}
	.records__link {
		color: var(--text-strong);
		text-decoration: none;
	}
	.records__link::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.records__link:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.records__link:focus-visible {
		outline: none;
	}
	.records__link:focus-visible::after {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
	/* Above the link that covers the row. */
	.records__session {
		position: relative;
		z-index: 1;
		color: var(--interactive-active-fg);
		text-decoration: none;
	}
	.records__session:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.records__session:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.quiet {
		color: var(--text-3);
	}
	.failure {
		color: var(--status-danger-fg);
	}
	.more {
		display: flex;
		justify-content: center;
		padding: var(--space-3);
	}
</style>
