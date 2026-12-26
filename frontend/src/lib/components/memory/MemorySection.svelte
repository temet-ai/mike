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
		/** How many items there are on all pages. */
		total?: number;
		/** False where the section's body says how many there are. */
		showTotal?: boolean;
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
		showTotal = true,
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
	let failed = $state<{ page: number; reason: string } | null>(null);

	async function turn(next: number): Promise<void> {
		turning = true;
		failed = null;
		try {
			await onPage?.(next);
			await tick();
			openAtFirstItem();
		} catch (err) {
			failed = { page: next, reason: err instanceof Error ? err.message : String(err) };
		} finally {
			turning = false;
		}
	}

	function openAtFirstItem(): void {
		if (!root || !head) return;
		const readPast = head.getBoundingClientRect().top - root.getBoundingClientRect().top > 2;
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
		<h2 class="ms-title">
			<span id={headingId}>{title}</span><span aria-live="polite">
				{showTotal && total > 0 ? ` · ${total.toLocaleString()}` : ''}
			</span>
		</h2>
		{#if hint}
			<TitleHint text={hint} {title} size={12} />
		{/if}
		{#if pageCount > 1}
			<div class="ms-pager">
				{#if failed}
					<p class="ms-failed" role="alert">
						Page {failed.page.toLocaleString()} did not load
						<TitleHint text={failed.reason} label="Why the page did not load" size={12} />
					</p>
				{/if}
				<ListPager label={title} {page} {pageCount} busy={turning} onPage={turn} />
			</div>
		{/if}
	</header>
	<div class="ms-body">
		{@render children()}
	</div>
</section>

<style>
	.ms {
		--edge: var(--edge-sm);
		/* A turned page lands with its heading where the heading sticks, so the pager stays under the
		   pointer: 44px less this frame's line, from where the window's scroll padding would put it. */
		scroll-margin-top: calc(43px - var(--control-h-lg) - var(--space-4));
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
		padding: calc(var(--space-1) + 1px) calc(var(--space-4) - 1px);
		border-bottom: var(--hairline) solid var(--border-subtle);
		background: var(--surface-card);
		clip-path: polygon(var(--edge) 0, 100% 0, 100% 100%, 0 100%, 0 var(--edge));
	}
	.ms-title {
		margin: 0;
		font-family: var(--font-display);
		font-size: var(--text-lg);
		font-weight: var(--weight-display);
		color: var(--text-strong);
	}
	.ms-pager {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-1) var(--space-4);
		margin-left: auto;
	}
	.ms-failed {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		margin: 0;
		font-size: var(--text-xs);
		color: var(--status-danger-fg);
	}
	.ms-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: var(--space-4) calc(var(--space-4) - 1px);
	}
	/* A control that takes focus scrolls clear of the heading above it. */
	.ms-body :global(:is(a, button, input, select, textarea, [tabindex])) {
		scroll-margin-top: 41px;
	}
</style>
