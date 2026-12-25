<!--
@component
Previous, next and a page number to type, for a list shown one page at a time. Its width depends on
the number of pages, never on the page shown, so the buttons stay under the pointer. At either end a
button keeps keyboard focus and ignores the press.
-->
<script lang="ts">
	import { ChevronLeft, ChevronRight } from '@lucide/svelte';
	import { Button } from '$lib/components/ui/button';

	interface Props {
		/** What the pages hold, such as "Relationships". It names every control. */
		label: string;
		/** Counted from 1. */
		page: number;
		pageCount: number;
		/** A page is being read: its answer decides `page`, so the controls ignore presses until then. */
		busy?: boolean;
		onPage: (page: number) => void | Promise<void>;
	}

	let { label, page, pageCount, busy = false, onPage }: Props = $props();

	function turn(next: number): void {
		if (!busy && next >= 1 && next <= pageCount) void onPage(next);
	}

	async function jump(event: Event): Promise<void> {
		const input = event.currentTarget as HTMLInputElement;
		const asked = Number.parseInt(input.value, 10);
		if (!busy && Number.isFinite(asked)) {
			const next = Math.min(pageCount, Math.max(1, asked));
			if (next !== page) await onPage(next);
		}
		input.value = String(page);
	}
</script>

<nav class="lp" aria-label="{label} pages" aria-busy={busy} data-slot="list-pager">
	<Button
		variant="outline"
		size="sm"
		class="w-7 px-0"
		aria-label="Previous page of {label}"
		aria-disabled={page <= 1}
		onclick={() => turn(page - 1)}
	>
		<ChevronLeft aria-hidden="true" />
	</Button>
	<span class="lp-place">
		Page
		<input
			class="lp-input"
			type="text"
			inputmode="numeric"
			autocomplete="off"
			aria-label="Page of {label}, out of {pageCount}"
			style:--digits={String(pageCount).length}
			value={page}
			onchange={jump}
		/>
		of {pageCount.toLocaleString()}
	</span>
	<Button
		variant="outline"
		size="sm"
		class="w-7 px-0"
		aria-label="Next page of {label}"
		aria-disabled={page >= pageCount}
		onclick={() => turn(page + 1)}
	>
		<ChevronRight aria-hidden="true" />
	</Button>
</nav>

<style>
	.lp {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
	}
	.lp-place {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		font-variant-numeric: tabular-nums;
		color: var(--text-2);
		white-space: nowrap;
	}
	.lp-input {
		box-sizing: border-box;
		inline-size: calc(var(--digits) * 1ch + 2 * var(--space-2) + 2px);
		block-size: calc(var(--control-h) - var(--space-1));
		padding: 0 var(--space-2);
		border: var(--hairline) solid var(--border-default);
		border-radius: var(--r-tol);
		background: var(--surface-2);
		color: var(--text-1);
		font: inherit;
		text-align: right;
	}
	.lp-input:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 1px;
	}
</style>
