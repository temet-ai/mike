<script lang="ts">
	import type { Snippet } from 'svelte';

	/** A list of names and what each holds, written as `dt` and `dd`. */
	interface Props {
		children: Snippet;
		/** Width of the names. */
		names?: string;
	}

	const { children, names = '128px' }: Props = $props();
</script>

<dl class="terms" style:--terms-names={names}>{@render children()}</dl>

<style>
	.terms {
		display: grid;
		grid-template-columns: var(--terms-names) minmax(0, 1fr);
		gap: var(--space-2) var(--space-4);
		margin: 0;
		font-size: var(--text-sm);
		line-height: 1.5;
	}
	.terms :global(dt) {
		color: var(--text-3);
		overflow-wrap: anywhere;
	}
	.terms :global(dd) {
		min-width: 0;
		margin: 0;
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
</style>
