<script lang="ts">
	import type { Question, RecordDetail, RecordItem } from '$lib/api/decisions';
	import CodeBlock from '$lib/components/message-view/CodeBlock.svelte';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { ShareBar } from '$lib/components/ui/share-bar';
	import {
		changeWords,
		hasTimes,
		modelAnswer,
		optionRows,
		questionGroups,
		receiptWords,
		wasOverridden
	} from '$lib/decisions/answers';
	import { formatProbability, questionText, textOf } from '$lib/decisions/format';
	import { answerWithChance, answerWord, methodWord, outcomeWords } from '$lib/decisions/words';
	import NotOffered from './NotOffered.svelte';
	import Part from './Part.svelte';

	/** A decision of several questions: each distinct text once, and one row per question under it. */
	interface Props {
		record: Pick<
			RecordDetail,
			'questions' | 'answers' | 'items' | 'not_offered' | 'outcome' | 'error' | 'text_held'
		>;
	}

	const { record }: Props = $props();

	const FIRST: DataTableColumn[] = [
		{ key: 'question', label: 'Question', width: '196px' },
		{ key: 'answered', label: 'Model answered', width: '236px' },
		{ key: 'used', label: 'mike used', width: '132px' }
	];

	interface Row {
		key: string;
		question: Question | undefined;
		item: RecordItem | undefined;
	}

	const questions = $derived(record.questions ?? {});
	const items = $derived(record.items ?? []);
	const failed = $derived(record.answers === null || record.answers === undefined);

	function rowsOf(key: string): Row[] {
		const own = items.filter((item) => item.question_key === key);
		const question = questions[key];
		return own.length === 0
			? [{ key, question, item: undefined }]
			: own.map((item) => ({ key, question, item }));
	}
	const groups = $derived(
		questionGroups(questions).map(({ question, keys }) => ({
			question,
			options: optionRows(question, null),
			rows: keys.flatMap(rowsOf)
		}))
	);
	/** Used without a question on record. */
	const strays = $derived(
		items
			.filter((item) => !(item.question_key in questions))
			.map((item): Row => ({ key: item.question_key, question: undefined, item }))
	);
	const hasReason = (item: RecordItem | undefined) =>
		item !== undefined && (wasOverridden(item) || (item.compared ?? []).length > 0);
	/** Few decisions have a reason in any row, and the receipts can use the room. */
	const reasons = $derived(items.some(hasReason));
	const columns = $derived<DataTableColumn[]>(
		reasons
			? [
					...FIRST,
					{ key: 'reason', label: 'Reason' },
					{ key: 'receipt', label: 'Receipt', width: '312px' }
				]
			: [...FIRST, { key: 'receipt', label: 'Receipt' }]
	);
	const dropped = $derived(
		[...new Set((record.not_offered ?? []).map((item) => item.question_key))].map((key) => ({
			key,
			items: (record.not_offered ?? []).filter((item) => item.question_key === key)
		}))
	);
</script>

{#snippet answerRow({ key, question, item }: Row)}
	{@const model = modelAnswer(question, record.answers?.[key], item)}
	<DataTableRow data-question={key}>
		<DataTableCell>
			{key}
			{#if item?.method && item.method !== 'local_model'}
				<div class="under">{methodWord(item.method)}</div>
			{/if}
		</DataTableCell>
		<DataTableCell>
			{#if model.word === null}
				<span class="quiet">nothing</span>
			{:else}
				<div class="model">
					<span class="model__word">{model.word}</span>
					{#if model.chance !== null}
						<ShareBar segments={[{ value: model.chance, tone: 'active' }]} max={1} />
						<span class="model__chance">{formatProbability(model.chance)}</span>
					{/if}
				</div>
				{#if model.others.length > 0}
					<div class="under">
						{model.others
							.map((other) => `${other.name} ${formatProbability(other.chance)}`)
							.join(', ')}
					</div>
				{/if}
			{/if}
		</DataTableCell>
		<DataTableCell>
			{#if item?.used === null || item?.used === undefined}
				<span class="quiet">not recorded</span>
			{:else}
				<span class:changed={wasOverridden(item)}>{answerWord(item.used)}</span>
			{/if}
		</DataTableCell>
		{#if reasons}
			<DataTableCell>
				{#if item && wasOverridden(item)}
					{changeWords(item)}
				{:else}
					<span class="sr-only">none</span>
				{/if}
				{#each item?.compared ?? [] as other, i (i)}
					<div class="under">
						{methodWord(other.method)}: {other.answer === null
							? 'nothing'
							: answerWithChance(other.answer, other.probability)}
					</div>
				{/each}
			</DataTableCell>
		{/if}
		<DataTableCell>
			{#each item?.uses ?? [] as use, i (i)}
				<div>{receiptWords(use)}</div>
			{:else}
				<span class="quiet">none for this question</span>
			{/each}
		</DataTableCell>
	</DataTableRow>
{/snippet}

<Part
	title="Questions and answers"
	help={Object.values(questions).some(hasTimes)
		? 'The model was sent these times in UTC. Here they are in your local time.'
		: undefined}
>
	{#if failed}
		<p class="failure">
			No answer: {outcomeWords(record.outcome)}.{#if record.error}&nbsp;{record.error}{/if}
		</p>
	{/if}
	<DataTable label="Questions and answers" {columns}>
		{#each groups as group, i (i)}
			<tbody>
				{#if !record.text_held}
					<tr>
						<th class="asked" scope="rowgroup" colspan={columns.length}>
							{#if group.options === null}
								<CodeBlock lang="json" code={textOf(group.question)} />
							{:else}
								<div class="asked__columns">
									<p>{questionText(group.question.instructions)}</p>
									<dl>
										{#each group.options as option (option.key)}
											<dt>{option.name}</dt>
											<dd>{option.text}</dd>
										{/each}
									</dl>
								</div>
							{/if}
						</th>
					</tr>
				{/if}
				{#each group.rows as row, r (r)}{@render answerRow(row)}{/each}
			</tbody>
		{/each}
		{#if strays.length > 0}
			<tbody>
				{#each strays as row, r (r)}{@render answerRow(row)}{/each}
			</tbody>
		{/if}
	</DataTable>
	{#each dropped as { key, items: left } (key)}
		<div class="dropped">
			<h3>Not offered for {key}</h3>
			<NotOffered items={left} />
		</div>
	{/each}
</Part>

<style>
	.failure {
		margin-bottom: var(--space-3);
		color: var(--status-danger-fg);
		font-size: var(--text-sm);
		line-height: 1.5;
		overflow-wrap: anywhere;
	}
	.asked {
		padding: var(--space-4) var(--space-2) var(--space-3) 0;
		border-bottom: var(--hairline) solid var(--border-subtle);
		font-size: var(--text-sm);
		font-weight: var(--weight-body);
		line-height: 1.55;
		text-align: left;
	}
	/* The answers start where the fourth column does. The three before it are 564px wide. */
	.asked__columns {
		display: grid;
		grid-template-columns: calc(564px + var(--space-2)) minmax(0, 1fr);
	}
	.asked p {
		padding-right: var(--space-6);
		color: var(--text-strong);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.asked dl {
		display: grid;
		align-content: start;
		grid-template-columns: fit-content(160px) minmax(0, 1fr);
		gap: var(--space-1) var(--space-4);
		margin: 0;
	}
	.asked dt {
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
	.asked dd {
		margin: 0;
		color: var(--text-2);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.model {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 84px 40px;
		align-items: center;
		gap: var(--space-2);
	}
	.model__word {
		color: var(--signal-active);
		overflow-wrap: anywhere;
	}
	.model__chance {
		color: var(--text-1);
		font-variant-numeric: tabular-nums lining-nums;
		text-align: right;
	}
	.changed {
		color: var(--status-warning-fg);
	}
	.quiet {
		color: var(--text-3);
	}
	.under {
		color: var(--text-3);
		font-size: var(--text-xs);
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
