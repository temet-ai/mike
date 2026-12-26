<script lang="ts">
	import { CircleOff } from '@lucide/svelte';
	import { resolve } from '$app/paths';
	import { offReason, type DecisionLayer } from '$lib/api/decisions';
	import { Button } from '$lib/components/ui/button';
	import { StatusMark } from '$lib/components/ui/status-mark';

	interface Props {
		layer: DecisionLayer | null | undefined;
	}

	const { layer }: Props = $props();
</script>

{#if layer?.on === false}
	<div class="off" role="status" data-slot="decisions-off">
		<StatusMark icon={CircleOff} tone="warning" label="Decisions are off" />
		<span class="off__reason">{offReason(layer)}</span>
		<Button variant="outline" size="sm" href={resolve('/settings/steering#decisions')}>
			Open settings
		</Button>
	</div>
{/if}

<style>
	.off {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		box-sizing: border-box;
		min-height: 44px;
		padding: var(--space-2) var(--space-4);
		border: var(--hairline) solid var(--border-subtle);
		background: var(--surface-2);
	}
	.off__reason {
		flex: 1;
		min-width: 0;
		color: var(--text-2);
		font-size: var(--text-sm);
		overflow-wrap: anywhere;
	}
</style>
