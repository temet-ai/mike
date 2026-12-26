<script lang="ts">
	import type { RecordDetail } from '$lib/api/decisions';
	import FactBlocks from '$lib/components/blind-checks/FactBlocks.svelte';
	import { NO_VALUE } from '$lib/decisions/format';
	import Part from './Part.svelte';

	interface Props {
		record: Pick<RecordDetail, 'facts'>;
		/** As high as the column beside it, with what does not fit in the scroll box. */
		filled?: boolean;
	}

	const { record, filled = false }: Props = $props();

	const facts = $derived(record.facts ?? {});
</script>

<div class="facts" data-filled={filled ? '' : undefined}>
	<Part title="Facts given">
		{#if Object.keys(facts).length > 0}
			<!-- svelte-ignore a11y_no_noninteractive_tabindex (a scroll area must take keys) -->
			<div class="facts__scroll" tabindex="0" role="group" aria-label="The facts">
				<FactBlocks {facts} />
			</div>
		{:else}
			<p class="quiet">{record.facts === undefined ? NO_VALUE : 'No facts were given.'}</p>
		{/if}
	</Part>
</div>

<style>
	.facts[data-filled],
	.facts[data-filled] > :global([data-slot='decision-part']) {
		display: flex;
		flex: 1 1 0;
		flex-direction: column;
	}
	.facts[data-filled] .facts__scroll {
		flex: 1 1 0;
		max-height: none;
	}
	.facts__scroll {
		max-height: 640px;
		overflow-y: auto;
		scrollbar-width: thin;
		scrollbar-color: var(--border-strong) transparent;
	}
	.facts__scroll:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.quiet {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
