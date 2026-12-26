<script lang="ts">
	import type { RecordDetail, RecordItem } from '$lib/api/decisions';
	import { changeWords, receiptWords, wasOverridden } from '$lib/decisions/answers';
	import { NO_VALUE } from '$lib/decisions/format';
	import { answerWithChance, answerWord, methodWord } from '$lib/decisions/words';
	import Part from './Part.svelte';
	import Terms from './Terms.svelte';

	/** What became of the answer to a decision's one question. */
	interface Props {
		record: Pick<RecordDetail, 'items'>;
	}

	const { record }: Props = $props();

	const only = $derived(record.items?.[0]);

	const usedBy = (item: RecordItem) =>
		[...new Set((item.uses ?? []).map((use) => use.consumer))].join(', ');
	const answered = (item: RecordItem) =>
		item.model_answer === null || item.model_answer === undefined
			? 'nothing'
			: answerWithChance(item.model_answer, item.probability);
	const used = (item: RecordItem) =>
		item.used === null || item.used === undefined ? 'not recorded' : answerWord(item.used);
</script>

<Part title="Answer and use">
	{#if record.items === undefined}
		<p class="quiet">{NO_VALUE}</p>
	{:else if only === undefined}
		<p class="quiet">mike did not note how this answer was used.</p>
	{:else}
		<Terms>
			<dt>Model answered</dt>
			<dd>{answered(only)}</dd>
			<dt>mike used</dt>
			<dd><span class:changed={wasOverridden(only)}>{used(only)}</span></dd>
			{#if wasOverridden(only)}
				<dt>Changed because</dt>
				<dd>{changeWords(only)}</dd>
			{/if}
			{#if only.method}
				<dt>Decided by</dt>
				<dd>{methodWord(only.method)}</dd>
			{/if}
			{#each only.compared ?? [] as other, i (i)}
				<dt>Compared with</dt>
				<dd>
					{methodWord(other.method)}: {other.answer === null
						? 'nothing'
						: answerWithChance(other.answer, other.probability)}
				</dd>
			{/each}
			{#if usedBy(only)}
				<dt>Used by</dt>
				<dd>{usedBy(only)}</dd>
			{/if}
			<dt>Receipt</dt>
			<dd>
				{#each only.uses ?? [] as use, i (i)}
					<div>{receiptWords(use)}</div>
				{:else}
					none for this decision
				{/each}
			</dd>
			{#if only.artifact_id}
				<dt>Fitted model</dt>
				<dd>model {only.artifact_id}</dd>
			{/if}
		</Terms>
	{/if}
</Part>

<style>
	.changed {
		color: var(--status-warning-fg);
	}
	.quiet {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
