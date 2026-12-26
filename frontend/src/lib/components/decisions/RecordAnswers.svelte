<script lang="ts">
	import type { NotOffered as Dropped, RecordDetail } from '$lib/api/decisions';
	import CodeBlock from '$lib/components/message-view/CodeBlock.svelte';
	import { ShareBar } from '$lib/components/ui/share-bar';
	import { hasTimes, optionRows } from '$lib/decisions/answers';
	import { formatProbability, textOf } from '$lib/decisions/format';
	import { outcomeWords } from '$lib/decisions/words';
	import NotOffered from './NotOffered.svelte';
	import Part from './Part.svelte';

	interface Props {
		record: Pick<
			RecordDetail,
			'questions' | 'answers' | 'not_offered' | 'outcome' | 'error' | 'answer'
		>;
		/** Over the full width of the panel, with the answers in two columns. */
		wide?: boolean;
	}

	const { record, wide = false }: Props = $props();

	const questions = $derived(Object.entries(record.questions ?? {}));
	const failed = $derived(record.answers === null || record.answers === undefined);

	function droppedFor(key: string): Dropped[] {
		return (record.not_offered ?? []).filter((item) => item.question_key === key);
	}
	const strays = $derived(
		(record.not_offered ?? []).filter((item) => !(item.question_key in (record.questions ?? {})))
	);
</script>

{#snippet notOffered(items: Dropped[])}
	{#if items.length > 0}
		<div class="dropped">
			<h3>Not offered</h3>
			<NotOffered {items} />
		</div>
	{/if}
{/snippet}

<Part
	title="Answers offered"
	help={questions.some(([, question]) => hasTimes(question))
		? 'The model was sent these times in UTC. Here they are in your local time.'
		: undefined}
>
	{#if failed}
		<p class="failure">
			No answer: {outcomeWords(record.outcome)}.{#if record.error}&nbsp;{record.error}{/if}
		</p>
	{/if}
	{#each questions as [key, question] (key)}
		{@const answer = record.answers?.[key]}
		{@const rows = optionRows(question, answer)}
		{#if rows === null}
			<CodeBlock lang="json" code={textOf({ question, answer })} />
		{:else}
			<ul
				class="options"
				data-wide={wide ? '' : undefined}
				style:--name="{Math.max(...rows.map((row) => row.name.length))}ch"
			>
				{#each rows as row (row.key)}
					<li data-chosen={row.chosen ? '' : undefined} data-option={row.key}>
						<span class="options__name">
							{row.name}{#if row.chosen}<span class="sr-only">, chosen</span>{/if}
						</span>
						<span class="options__text">{row.text}</span>
						{#if row.chance !== null}
							<ShareBar
								segments={[{ value: row.chance, tone: row.chosen ? 'active' : 'quiet' }]}
								max={1}
							/>
							<span class="options__chance">{formatProbability(row.chance)}</span>
						{/if}
					</li>
				{/each}
			</ul>
			{#if question.type === 'score' && typeof (answer as { score?: unknown })?.score === 'number'}
				<p class="score">Answered {(answer as { score: number }).score}</p>
			{/if}
		{/if}
		{@render notOffered(droppedFor(key))}
	{/each}
	{@render notOffered(strays)}
</Part>

<style>
	.failure {
		margin-bottom: var(--space-3);
		color: var(--status-danger-fg);
		font-size: var(--text-sm);
		line-height: 1.5;
		overflow-wrap: anywhere;
	}
	ul {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.options {
		display: grid;
		grid-template-columns: fit-content(160px) minmax(0, 1fr) 120px 44px;
		column-gap: var(--space-3);
		font-size: var(--text-sm);
		line-height: 1.5;
	}
	.options > li {
		display: grid;
		grid-column: 1 / -1;
		grid-template-columns: subgrid;
		align-items: baseline;
		padding-block: var(--space-2);
	}
	.options > li + li {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	/* In columns no two answers share a grid, so each sets the same widths. */
	.options[data-wide] {
		display: block;
		columns: 2;
		column-gap: var(--space-6);
	}
	.options[data-wide] > li {
		grid-template-columns: clamp(44px, var(--name), 190px) minmax(0, 1fr) 84px 40px;
		column-gap: var(--space-3);
		break-inside: avoid;
		border-top: var(--hairline) solid var(--border-subtle);
	}
	/* On the first line, where the name and the chance stand. */
	.options > li :global([data-slot='share-bar']) {
		align-self: start;
		margin-top: 6px;
	}
	.options__name {
		min-width: 44px;
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
	.options__text {
		color: var(--text-2);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.options__chance {
		color: var(--text-2);
		font-variant-numeric: tabular-nums lining-nums;
		text-align: right;
	}
	[data-chosen] > .options__name,
	[data-chosen] > .options__chance {
		color: var(--signal-active);
	}
	[data-chosen] > .options__text {
		color: var(--text-1);
	}
	.score {
		padding-top: var(--space-2);
		color: var(--text-1);
		font-size: var(--text-sm);
	}
	.dropped {
		margin-top: var(--space-4);
	}
	.dropped > h3 {
		margin: 0 0 var(--space-1);
		color: var(--text-3);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		font-weight: var(--weight-body);
	}
</style>
