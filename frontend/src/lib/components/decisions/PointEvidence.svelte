<script lang="ts">
	import { EyeOff } from '@lucide/svelte';
	import type { LabelSource, PointDetail, Share } from '$lib/api/decisions';
	import { checksHref } from '$lib/components/blind-checks/links';
	import { Button } from '$lib/components/ui/button';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { formatCount, formatDay, NO_VALUE } from '$lib/decisions/format';
	import { groupOf, provenSources } from '$lib/decisions/learning';
	import { axisWord, writerWord } from '$lib/decisions/words';
	import AnswerCounts from './AnswerCounts.svelte';
	import Part from './Part.svelte';
	import PartRow from './PartRow.svelte';
	import ProvenCell from './ProvenCell.svelte';

	interface Props {
		point: PointDetail;
		now?: number;
	}

	const { point, now = Date.now() }: Props = $props();

	const labels = $derived(point.labels);
	/** Only cases mike answered in the window, so that the rows add up to the figure above them. */
	const proven = $derived(provenSources(point.training ?? []));
	const clues = $derived((point.label_sources ?? []).filter((row) => groupOf(row) === 'partial'));
	const same = $derived((point.label_sources ?? []).filter((row) => groupOf(row) === 'agreement'));

	const REVIEWERS = [
		{ key: 'claude', name: 'Claude' },
		{ key: 'jev', name: 'Jev' }
	] as const;
	const agreements = $derived(
		REVIEWERS.flatMap(({ key, name }) => {
			const share: Share | undefined = labels?.[key];
			return share && share.total > 0
				? [`${name} ${formatCount(share.right)} of ${formatCount(share.total)}`]
				: [];
		})
	);
	const unknown = $derived([
		{ what: 'Nobody reacted in time', count: labels?.silence },
		{ what: "Judged by mike's own model", count: labels?.own_model },
		{ what: 'Writer not known', count: labels?.unknown }
	]);
	const unknownSum = $derived(
		unknown.every((row) => row.count === undefined)
			? undefined
			: unknown.reduce((sum, row) => sum + (row.count ?? 0), 0)
	);

	/** The question is named only where the point asks more than one. */
	const several = $derived(new Set(proven.map((row) => row.axis)).size > 1);
	const PROVEN = $derived<DataTableColumn[]>([
		{ key: 'source', label: 'Source', width: '244px' },
		...(several ? [{ key: 'question', label: 'Question', width: '140px' }] : []),
		{ key: 'writer', label: 'Writer', width: '84px' },
		{ key: 'right', label: 'Proven right', width: '132px' },
		{ key: 'answers', label: 'Right, by answer' },
		{ key: 'last', label: 'Last', width: '80px', align: 'end' }
	]);
	/** In a narrow part the writer stands under the source, in a wide one beside it. */
	const heads = (first: string, second: string, wide: boolean): DataTableColumn[] => [
		{ key: 'source', label: 'Source' },
		...(wide ? [{ key: 'writer', label: 'Writer', width: '84px' }] : []),
		{ key: 'first', label: first, width: '56px', align: 'end' as const },
		{ key: 'second', label: second, width: '84px', align: 'end' as const },
		{ key: 'last', label: 'Last', width: '62px', align: 'end' as const }
	];

	/** A list of this many rows is too long to stand beside a part of one line. */
	const LONG = 2;
	const long = $derived({ clues: clues.length >= LONG, same: same.length >= LONG });
</script>

{#snippet labelTable(
	name: string,
	[first, second]: [string, string],
	rows: LabelSource[],
	wide: boolean
)}
	<DataTable label={name} columns={heads(first, second, wide)}>
		<tbody>
			{#each rows as row, i (i)}
				<DataTableRow>
					<DataTableCell>
						{row.source}
						{#if !wide}<div class="under">{writerWord(row.writer)}</div>{/if}
						{#if row.counted === false}
							<div class="under">only cases the judge was unsure about, not counted above</div>
						{/if}
					</DataTableCell>
					{#if wide}<DataTableCell>{writerWord(row.writer)}</DataTableCell>{/if}
					<DataTableCell align="end" mono>{formatCount(row.right)}</DataTableCell>
					<DataTableCell align="end" mono>{formatCount(row.wrong)}</DataTableCell>
					<DataTableCell align="end">{formatDay(row.last_at, now)}</DataTableCell>
				</DataTableRow>
			{/each}
		</tbody>
	</DataTable>
{/snippet}

{#snippet cluesPart()}
	<Part
		title="Clues"
		help="Later events that say part of the answer, or only settle the easy cases. In these tables a decision with two labels counts once in the figure above and once in each row."
	>
		{#if labels?.partial === undefined}
			<p class="summary">{NO_VALUE}</p>
		{:else if labels.partial.total > 0}
			<p class="summary">
				{formatCount(labels.partial.right)} for, {formatCount(
					labels.partial.total - labels.partial.right
				)} against
			</p>
		{:else}
			<p class="empty">No clues in this window.</p>
		{/if}
		{#if clues.length > 0}{@render labelTable('Clues', ['For', 'Against'], clues, long.clues)}{/if}
	</Part>
{/snippet}

{#snippet samePart()}
	<Part
		title="Same answer as a reviewer"
		help="Another model answered the same questions. This shows agreement and is left out of training."
	>
		{#if labels?.claude === undefined && labels?.jev === undefined}
			<p class="summary">{NO_VALUE}</p>
		{:else}
			{#if agreements.length > 0}
				<p class="summary">{agreements.join(', ')}</p>
			{:else}
				<p class="empty">No reviewer answered these questions in this window.</p>
			{/if}
		{/if}
		{#if same.length > 0}{@render labelTable(
				'Same answer as a reviewer',
				['Same', 'Different'],
				same,
				long.same
			)}{/if}
	</Part>
{/snippet}

{#snippet unknownPart()}
	<Part title="Outcome not known" help="Nothing can be read from these about right or wrong.">
		{#if unknownSum === 0}
			<p class="empty">None in this window.</p>
		{:else}
			<p class="summary">
				{unknownSum === undefined ? NO_VALUE : formatCount(unknownSum)}
			</p>
			<dl class="unknown">
				{#each unknown as row (row.what)}
					<div>
						<dt>{row.what}</dt>
						<dd>{row.count === undefined ? NO_VALUE : formatCount(row.count)}</dd>
					</div>
				{/each}
			</dl>
		{/if}
	</Part>
{/snippet}

<Part
	title="Proven"
	help="Checked against something other than a model, over the whole question. Only these cases can train and test a learned model."
>
	{#snippet actions()}
		<Button variant="outline" size="sm" href={checksHref({ point: point.point })}>
			<EyeOff aria-hidden="true" />New blind check
		</Button>
	{/snippet}
	<div class="summary summary--proven"><ProvenCell share={labels?.independent} /></div>
	{#if proven.length > 0}
		<DataTable label="Proven" columns={PROVEN} class="proven">
			<tbody>
				{#each proven as row (row.key)}
					<DataTableRow>
						<DataTableCell>
							{row.source}
							{#if row.observes}<div class="under">{row.observes}</div>{/if}
						</DataTableCell>
						{#if several}<DataTableCell>{axisWord(row.axis)}</DataTableCell>{/if}
						<DataTableCell>{writerWord(row.writer)}</DataTableCell>
						<DataTableCell class="proven__share">
							<ProvenCell share={{ right: row.right, total: row.total }} />
						</DataTableCell>
						<DataTableCell><AnswerCounts answers={row.answers} /></DataTableCell>
						<DataTableCell align="end">{formatDay(row.last_at, now)}</DataTableCell>
					</DataTableRow>
				{/each}
			</tbody>
		</DataTable>
	{:else if labels?.independent?.total === 0}
		<p class="empty">No proven cases yet. Proof needed: {point.evidence ?? NO_VALUE}</p>
	{/if}
</Part>
<!-- Side by side while each is short. A long list gets the room, with the short ones on top of each other beside it. -->
{#if long.clues && long.same}
	<PartRow>{@render cluesPart()}{@render samePart()}</PartRow>
	{@render unknownPart()}
{:else if long.clues || long.same}
	<PartRow columns="minmax(0, 2fr) minmax(0, 1fr)">
		{#if long.clues}{@render cluesPart()}{:else}{@render samePart()}{/if}
		<div class="stack">
			{#if long.clues}{@render samePart()}{:else}{@render cluesPart()}{/if}
			{@render unknownPart()}
		</div>
	</PartRow>
{:else}
	<PartRow columns="minmax(0, 1fr) minmax(0, 1fr) minmax(0, 1fr)">
		{@render cluesPart()}{@render samePart()}{@render unknownPart()}
	</PartRow>
{/if}

<style>
	.stack {
		min-width: 0;
	}
	.stack > :global(* + *) {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.unknown {
		max-width: 420px;
		margin: 0;
		font-size: var(--text-sm);
	}
	.unknown > div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-4);
		padding-block: var(--space-2);
	}
	.unknown > div + div {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.unknown dt {
		color: var(--text-3);
	}
	.unknown dd {
		margin: 0;
		color: var(--text-1);
		font-variant-numeric: tabular-nums lining-nums;
	}
	.summary {
		margin-bottom: var(--space-2);
		color: var(--text-1);
		font-size: var(--text-md);
		font-variant-numeric: tabular-nums lining-nums;
	}
	.summary--proven {
		width: 160px;
		margin-inline: calc(-1 * var(--space-2));
	}
	.empty {
		color: var(--text-3);
		font-size: var(--text-sm);
		line-height: 1.5;
	}
	.under {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	/* The share brings its own padding. */
	:global(.proven .proven__share) {
		padding: 2px 0 0;
	}
</style>
