<script lang="ts">
	import { Info } from '@lucide/svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';

	interface Props {
		text: string;
		label: string;
		size?: number;
	}

	const { text, label, size = 14 }: Props = $props();
</script>

<Tooltip {text}>
	{#snippet child({ props })}
		<button type="button" {...props} class="title-hint" aria-label={label} data-slot="title-hint">
			<Info {size} aria-hidden="true" />
		</button>
	{/snippet}
</Tooltip>

<style>
	.title-hint {
		position: relative;
		display: inline-flex;
		flex-shrink: 0;
		align-items: center;
		justify-content: center;
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--text-faint);
		cursor: help;
	}
	.title-hint:hover,
	.title-hint:focus-visible {
		color: var(--text-strong);
	}
	.title-hint:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
</style>
