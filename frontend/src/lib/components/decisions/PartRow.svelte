<script lang="ts">
	import type { Snippet } from 'svelte';

	/** Parts side by side in one panel, with a hairline between them. */
	interface Props {
		/** Grid columns. Two equal ones unless given. */
		columns?: string;
		children: Snippet;
	}

	const { columns = 'minmax(0, 1fr) minmax(0, 1fr)', children }: Props = $props();
</script>

<div class="part-row" style:grid-template-columns={columns}>{@render children()}</div>

<style>
	.part-row {
		display: grid;
	}
	.part-row > :global(* + *) {
		border-left: var(--hairline) solid var(--border-subtle);
	}
</style>
