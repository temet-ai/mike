<!--
@component
The facts a question was asked with, in full: texts with their line breaks, lists of messages and other
things as blocks, lists of names as lists, everything else as JSON. It has no scroll box of its own.
-->
<script lang="ts">
	import CodeBlock from '$lib/components/message-view/CodeBlock.svelte';
	import { factBlocks, isBody, wordList, type FactBlock } from '$lib/decisions/facts';
	import { formatInstant, textOf } from '$lib/decisions/format';

	interface Props {
		facts: Record<string, unknown>;
	}

	const { facts }: Props = $props();

	const entries = $derived(
		Object.entries(facts).map(([key, value]) => ({ key, value, blocks: factBlocks(value) }))
	);
	const isPlain = (value: unknown) => typeof value !== 'object' || value === null;
	/** An empty text is written out, so that it does not look like a fault of the page. */
	const plainText = (value: unknown) =>
		value === null ? 'null' : value === '' ? '""' : textOf(value);
</script>

{#snippet stored(value: unknown)}
	{@const words = wordList(value)}
	{#if words !== null}
		<ul class="words">
			{#each words as word, i (i)}<li>{word}</li>{/each}
		</ul>
	{:else}
		<CodeBlock lang="json" code={textOf(value)} />
	{/if}
{/snippet}

{#snippet head(block: FactBlock)}
	{#if block.name !== null || block.times.length > 0 || block.notes.length > 0}
		<div class="block__head">
			{#if block.name !== null}<strong>{block.name}</strong>{/if}
			{#each block.notes as note (note.key)}
				<span>{note.key} <span class="block__value">{note.value}</span></span>
			{/each}
			{#each block.times as time (time.key)}
				<span>
					{time.key}
					<time class="block__value" datetime={time.value} title={time.value}>
						{formatInstant(time.value)}
					</time>
				</span>
			{/each}
		</div>
	{/if}
{/snippet}

<div class="facts" data-slot="fact-blocks">
	{#each entries as { key, value, blocks } (key)}
		<div class="fact" data-fact={key}>
			<h3>{key}</h3>
			{#if isPlain(value)}
				<div class="fact__text">{plainText(value)}</div>
			{:else if blocks !== null}
				{#each blocks as block, i (i)}
					<div class="block">
						{@render head(block)}
						{#each block.texts as text (text.key)}
							{#if !isBody(text.key)}<h4>{text.key}</h4>{/if}
							<div class="fact__text">{text.value}</div>
						{/each}
						{#each block.rest as part (part.key)}
							<h4>{part.key}</h4>
							{@render stored(part.value)}
						{/each}
					</div>
				{/each}
			{:else}
				{@render stored(value)}
			{/if}
		</div>
	{/each}
</div>

<style>
	.fact + .fact {
		margin-top: var(--space-4);
	}
	.fact > h3 {
		margin: 0 0 var(--space-1);
		color: var(--text-3);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		font-weight: var(--weight-body);
		overflow-wrap: anywhere;
	}
	.fact__text {
		color: var(--text-1);
		font-size: var(--text-sm);
		line-height: 1.55;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	/* As many columns as there is room for. */
	.words {
		margin: 0;
		padding: 0;
		columns: 200px;
		column-gap: var(--space-4);
		color: var(--text-1);
		font-size: var(--text-sm);
		line-height: 1.55;
		list-style: none;
		overflow-wrap: anywhere;
	}
	.words > li {
		break-inside: avoid;
	}
	.fact h4 {
		margin: var(--space-2) 0 2px;
		color: var(--text-3);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		font-weight: var(--weight-body);
		overflow-wrap: anywhere;
	}
	.block {
		padding-block: var(--space-3);
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.block:last-child {
		padding-bottom: 0;
	}
	.block__head {
		display: flex;
		flex-wrap: wrap;
		gap: 2px var(--space-4);
		margin-bottom: var(--space-1);
		color: var(--text-3);
		font-size: var(--text-xs);
		line-height: 1.5;
		overflow-wrap: anywhere;
	}
	.block__head > strong {
		color: var(--text-strong);
		font-weight: var(--weight-medium);
	}
	.block__value {
		color: var(--text-2);
	}
</style>
