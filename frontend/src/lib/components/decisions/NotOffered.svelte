<script lang="ts">
	import type { NotOffered } from '$lib/api/decisions';

	/** Candidates that were dropped before the question was asked, and by what. */
	interface Props {
		items: NotOffered[];
	}

	const { items }: Props = $props();
</script>

<ul data-slot="not-offered">
	{#each items as item, i (i)}
		<li>
			<span class="item">{item.item}</span>
			<span>left out by {item.by}</span>
			<span class="score">{item.score === null ? '' : item.score.toFixed(2)}</span>
		</li>
	{/each}
</ul>

<style>
	ul {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) 44px;
		gap: var(--space-3);
		padding-block: var(--space-1);
		color: var(--text-3);
		font-size: var(--text-xs);
		overflow-wrap: anywhere;
	}
	.item {
		color: var(--text-2);
	}
	.score {
		font-variant-numeric: tabular-nums lining-nums;
		text-align: right;
	}
</style>
