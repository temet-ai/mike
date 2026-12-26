<script lang="ts">
	import InlineMarkdown from '$lib/components/shared/InlineMarkdown.svelte';
	import { splitCode } from '$lib/wright/present';

	interface Props {
		/** A JSON object whose fields are shown whole: scalars as text with code as code, nested values as JSON. */
		facts: unknown;
		label: string;
	}

	const { facts, label }: Props = $props();

	const entries = $derived(
		facts !== null && typeof facts === 'object' && !Array.isArray(facts)
			? Object.entries(facts as Record<string, unknown>)
			: []
	);

	function scalar(value: unknown): string | null {
		if (typeof value === 'string') return value;
		if (typeof value === 'number' || typeof value === 'boolean') return String(value);
		if (value === null) return '—';
		return null;
	}
</script>

<!-- prettier-ignore -->
{#snippet value(text: string)}{#each splitCode(text) as part, i (i)}{#if part.code}<InlineMarkdown text={part.text} />{:else}{part.text}{/if}{/each}{/snippet}

{#if entries.length > 0}
	<dl class="facts" aria-label={label} data-slot="wright-facts">
		{#each entries as [key, fact] (key)}
			{@const text = scalar(fact)}
			<dt>{key}</dt>
			<dd>
				{#if text !== null}
					{@render value(text)}
				{:else}
					<pre>{JSON.stringify(fact, null, 2)}</pre>
				{/if}
			</dd>
		{/each}
	</dl>
{:else if facts !== null && facts !== undefined && typeof facts !== 'object'}
	<p class="facts__plain" aria-label={label}>{@render value(String(facts))}</p>
{/if}

<style>
	.facts {
		display: grid;
		grid-template-columns: max-content minmax(0, 1fr);
		gap: var(--space-1) var(--space-3);
		margin: 0;
		font-family: var(--font-mono);
		font-size: var(--text-caption);
	}

	.facts dt {
		color: var(--text-3);
	}

	.facts dd {
		margin: 0;
		color: var(--text-1);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}

	.facts pre {
		margin: 0;
		overflow-x: auto;
		font: inherit;
	}

	.facts__plain {
		margin: 0;
		font-family: var(--font-mono);
		font-size: var(--text-caption);
		color: var(--text-1);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
</style>
