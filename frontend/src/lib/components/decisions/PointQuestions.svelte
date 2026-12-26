<script lang="ts">
	import type { PointDetail, WindowDays } from '$lib/api/decisions';
	import CodeBlock from '$lib/components/message-view/CodeBlock.svelte';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { lastingNames, optionRows, questionGroups } from '$lib/decisions/answers';
	import {
		formatCount,
		formatMoment,
		formatMs,
		NO_VALUE,
		questionText,
		textOf,
		windowLabel
	} from '$lib/decisions/format';
	import { pointHref } from '$lib/decisions/links';
	import { nameOf } from '$lib/decisions/weekly';
	import { heldVersion, questionType } from '$lib/decisions/words';
	import { formatRelative } from '$lib/time';
	import Part from './Part.svelte';

	interface Props {
		point: PointDetail;
		days: WindowDays;
		now?: number;
	}

	const { point, days, now = Date.now() }: Props = $props();

	const isPresent = (name: string) => (point.variants ?? []).includes(name);
	/** Present versions first, then the replaced ones that still answered in the window. */
	const sets = $derived(
		[...(point.questions ?? [])].sort(
			(a, b) =>
				Number(isPresent(b.question_set)) - Number(isPresent(a.question_set)) ||
				Date.parse(b.last_at) - Date.parse(a.last_at)
		)
	);

	const asked = $derived(new Set(sets.map((set) => set.question_set)));
	const called = $derived(
		[...(point.versions ?? [])].sort((a, b) => Date.parse(b.last_at) - Date.parse(a.last_at))
	);
	/** Present versions without a call, in the window or before it. */
	const unasked = $derived(
		(point.variants ?? []).filter(
			(name) => !asked.has(name) && !called.some((row) => row.question_set === name)
		)
	);
	/** Versions that were asked and whose text the API does not send. */
	const untold = $derived(called.filter((row) => !asked.has(row.question_set)));

	const COLUMNS: DataTableColumn[] = [
		{ key: 'version', label: 'Version', width: '260px' },
		{ key: 'model', label: 'Model' },
		{ key: 'asked', label: 'Asked', width: '90px', align: 'end' },
		{ key: 'answered', label: 'Answered', width: '100px', align: 'end' },
		{ key: 'median', label: 'Median', width: '100px', align: 'end' },
		{ key: 'p95', label: '95%', width: '100px', align: 'end' },
		{ key: 'first', label: 'First', width: '120px', align: 'end' },
		{ key: 'last', label: 'Last', width: '120px', align: 'end' }
	];
</script>

{#each sets as set (`${set.question_set}/${set.hash}`)}
	<section class="set" aria-label={set.question_set}>
		<div class="set__head">
			<h2>{set.question_set}</h2>
			<span>
				{isPresent(set.question_set) ? '' : 'replaced, '}last asked {formatRelative(
					set.last_at,
					now
				)}
			</span>
			<span class="set__hash">{set.hash}</span>
		</div>
		{#if set.text_held}
			{@const names = lastingNames(Object.keys(set.questions))}
			<p class="quiet held">
				{heldVersion(set.text_held)}{names.length > 0 ? ` It asks: ${names.join(', ')}.` : ''}
			</p>
		{/if}
		{#each set.text_held ? [] : questionGroups(set.questions) as { question, keys } (keys[0])}
			{@const criteria = optionRows(question, null)}
			<div class="question">
				<div>
					{#each keys as key (key)}<div class="question__key">{key}</div>{/each}
					<div class="question__type">{questionType(question.type)}</div>
				</div>
				{#if criteria === null}
					<CodeBlock lang="json" code={textOf(question)} />
				{:else}
					<div>
						<p class="question__text">{questionText(question.instructions)}</p>
						<dl>
							{#each criteria as option (option.key)}
								<dt>{option.name}</dt>
								<dd>{option.text}</dd>
							{/each}
						</dl>
					</div>
				{/if}
			</div>
		{/each}
	</section>
{/each}
{#if unasked.length > 0}
	<Part title="Present versions">
		<p class="quiet">These versions have not been asked yet.</p>
		<ul>
			{#each unasked as name (name)}<li>{name}</li>{/each}
		</ul>
	</Part>
{/if}
{#if untold.length > 0}
	<Part
		title="{sets.length > 0 ? 'Earlier versions asked' : 'Asked'} in the last {windowLabel(days)}"
	>
		<DataTable label="Versions asked" columns={COLUMNS}>
			<tbody>
				{#each untold as row (`${row.question_set}/${row.model}`)}
					<DataTableRow>
						<DataTableCell>{row.question_set}</DataTableCell>
						<DataTableCell>{nameOf(row.model)}</DataTableCell>
						<DataTableCell align="end" mono>{formatCount(row.calls)}</DataTableCell>
						<DataTableCell align="end" mono>{formatCount(row.answered)}</DataTableCell>
						<DataTableCell align="end" mono>{formatMs(row.p50_ms)}</DataTableCell>
						<DataTableCell align="end" mono>{formatMs(row.p95_ms)}</DataTableCell>
						<DataTableCell align="end">{formatMoment(row.first_at)}</DataTableCell>
						<DataTableCell align="end">{formatMoment(row.last_at)}</DataTableCell>
					</DataTableRow>
				{/each}
			</tbody>
		</DataTable>
		<p class="quiet where">
			The text of these versions stands on each decision they were asked for, under
			<a class="link" href={pointHref(point.point, { days, tab: 'decisions' })}>Decisions</a>.
		</p>
	</Part>
{/if}
{#if sets.length + unasked.length + untold.length === 0}
	<p class="empty">
		{point.questions === undefined ? NO_VALUE : 'This point has no questions on record.'}
	</p>
{/if}

<style>
	.held {
		margin: 0;
		padding: 0 var(--space-4) var(--space-4);
		line-height: 1.55;
	}
	.set__head {
		display: flex;
		align-items: baseline;
		gap: var(--space-4);
		padding: var(--space-4) var(--space-4) var(--space-3);
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.set__hash {
		margin-left: auto;
		overflow-wrap: anywhere;
	}
	.set__head > h2 {
		margin: 0;
		color: var(--text-strong);
		font-family: var(--font-mono);
		font-size: var(--text-md);
		font-weight: var(--weight-medium);
		overflow-wrap: anywhere;
	}
	.question {
		display: grid;
		grid-template-columns: 220px minmax(0, 1fr);
		gap: var(--space-4);
		padding: var(--space-3) var(--space-4) var(--space-4);
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.question__key {
		color: var(--text-1);
		font-size: var(--text-md);
		overflow-wrap: anywhere;
	}
	.question__type {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.question__text {
		max-width: 100ch;
		margin: 0 0 var(--space-3);
		color: var(--text-1);
		font-size: var(--text-md);
		line-height: 1.55;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	dl {
		display: grid;
		grid-template-columns: 120px minmax(0, 1fr);
		gap: var(--space-1) var(--space-4);
		margin: 0;
		font-size: var(--text-sm);
		line-height: 1.5;
	}
	dt {
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
	dd {
		max-width: 100ch;
		margin: 0;
		color: var(--text-2);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	ul {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-6);
		margin: var(--space-2) 0 0;
		padding: 0;
		list-style: none;
		color: var(--text-1);
		font-size: var(--text-sm);
		line-height: 1.7;
	}
	.quiet {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.where {
		margin-top: var(--space-3);
	}
	.link {
		color: var(--interactive-active-fg);
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.empty {
		margin: 0;
		padding: var(--space-4);
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
