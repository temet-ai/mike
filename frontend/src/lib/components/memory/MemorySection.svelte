<!--
@component
One section of the memory page: a frame, the section's heading and, when it has more than one page,
its pager. The heading stays under the top bar while the section is read, so the pager is in reach
from the bottom of a long page. A new page opens at its first item.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import type { Snippet } from 'svelte';
	import TitleHint from '$lib/components/shared/TitleHint.svelte';
	import ListPager from './ListPager.svelte';
	import { pageCountOf } from './listPages';

	interface Props {
		title: string;
		/** Explains the section, in a tooltip beside its heading. */
		hint?: string;
		total?: number;
		/** One of the items, such as "relation". */
		noun: string;
		/** Counted from 1. */
		page?: number;
		perPage: number;
		/** Shows another page. It throws when that page cannot be read, and the one shown stays. */
		onPage?: (page: number) => void | Promise<void>;
		testId?: string;
		children: Snippet;
	}

	let {
		title,
		hint,
		total = 0,
		noun,
		page = 1,
		perPage,
		onPage,
		testId,
		children
	}: Props = $props();

	const headingId = $props.id();
	const pageCount = $derived(pageCountOf(total, perPage));

	let root = $state<HTMLElement | null>(null);
	let head = $state<HTMLElement | null>(null);
	let turning = $state(false);
	let turnError = $state<string | null>(null);

	async function turn(next: number): Promise<void> {
		turning = true;
		turnError = null;
		try {
			await onPage?.(next);
			await tick();
			openAtFirstItem();
		} catch (err) {
			turnError = `Page ${next} did not load: ${err instanceof Error ? err.message : String(err)}`;
		} finally {
			turning = false;
		}
	}

	function openAtFirstItem(): void {
		if (!root || !head) return;
		const readPast = head.getBoundingClientRect().top - root.getBoundingClientRect().top > 1;
		if (readPast) root.scrollIntoView({ block: 'start' });
	}
</script>

<section
	bind:this={root}
	class="ms edge"
	data-design="funk"
	aria-labelledby={headingId}
	data-slot="memory-section"
	data-testid={testId}
>
	<header bind:this={head} class="ms-head">
		<h2 id={headingId} class="machine ms-title">{title}</h2>
		{#if hint}
			<TitleHint text={hint} {title} size={12} />
		{/if}
		<span class="ms-count" aria-live="polite">
			{#if total > 0}{total.toLocaleString()} {total === 1 ? noun : `${noun}s`}{/if}
		</span>
		{#if pageCount > 1}
			<div class="ms-pager">
				<ListPager label={title} {page} {pageCount} busy={turning} onPage={turn} />
			</div>
		{/if}
	</header>
	<div class="ms-body">
		{#if turnError}
			<p class="ms-error" role="alert">{turnError}</p>
		{/if}
		{@render children()}
	</div>
</section>

<style>
	.ms {
		--edge: var(--edge-sm);
		min-width: 0;
		/* The frame's own line. The heading and the body pad themselves; the cards inside read --edge-pad. */
		padding: 1px;
	}
	.ms-head {
		position: sticky;
		/* The height of the top bar, which stays at the top of the window. */
		top: 44px;
		z-index: 2;
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-2);
		box-sizing: border-box;
		min-block-size: 41px;
		padding: calc(var(--space-1) + 1px) var(--space-4);
		border-bottom: var(--hairline) solid var(--border-subtle);
		background: var(--surface-card);
		clip-path: polygon(var(--edge) 0, 100% 0, 100% 100%, 0 100%, 0 var(--edge));
	}
	.ms-title {
		margin: 0;
		font-size: var(--text-xs);
		color: var(--text-1);
	}
	.ms-count {
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		color: var(--text-2);
	}
	.ms-pager {
		margin-left: auto;
	}
	.ms-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: var(--space-4);
	}
	.ms-error {
		margin: 0;
		font-size: var(--text-xs);
		color: var(--status-danger-fg);
		overflow-wrap: anywhere;
	}
</style>
