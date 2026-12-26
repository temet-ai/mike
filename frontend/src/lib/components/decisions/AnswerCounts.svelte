<script lang="ts">
	import { formatCount } from '$lib/decisions/format';

	/** How often each answer was proven right, in columns that line up from row to row. */
	interface Props {
		/** The same answers in the same order in every row of a question. */
		answers: { answer: string; right: number; wrong: number }[];
	}

	const { answers }: Props = $props();

	/** Room for the longest name, and at least for "53 wrong". A longer name than this wraps. */
	const letters = $derived(Math.min(24, Math.max(8, ...answers.map((a) => a.answer.length))));
</script>

<dl class="answers" data-slot="answer-counts" style:--answer-letters="{letters}ch">
	{#each answers as { answer, right, wrong } (answer)}
		<div data-none={right + wrong === 0 ? '' : undefined}>
			<dt>{answer}</dt>
			<dd>
				<span class="answers__right">{formatCount(right)}</span><span class="sr-only"> right</span>
				{#if wrong > 0}<span class="answers__wrong">{formatCount(wrong)} wrong</span>{/if}
			</dd>
		</div>
	{/each}
</dl>

<style>
	.answers {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(var(--answer-letters), 1fr));
		gap: var(--space-2) var(--space-1);
		margin: 0;
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		line-height: 1.4;
		font-variant-numeric: tabular-nums lining-nums;
	}
	dt {
		color: var(--text-3);
		overflow-wrap: anywhere;
	}
	dd {
		margin: 0;
	}
	.answers__right {
		color: var(--text-1);
		font-size: var(--text-md);
	}
	[data-none] .answers__right {
		color: var(--text-3);
	}
	.answers__wrong {
		display: block;
		color: var(--status-danger-fg);
		white-space: nowrap;
	}
</style>
