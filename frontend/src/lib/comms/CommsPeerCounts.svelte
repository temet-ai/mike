<script lang="ts">
	import { Network } from '@lucide/svelte';
	import type { SessionFleetDto } from './types';

	interface Props {
		dto: SessionFleetDto | null;
		unavailable: boolean;
	}

	const { dto, unavailable }: Props = $props();
</script>

<div
	class="comms-counts"
	class:comms-counts--muted={!dto}
	data-augmented-ui="tl-clip br-clip border"
>
	<Network size={13} aria-hidden="true" />
	{#if dto}
		<span class="comms-counts__stat">
			<span class="comms-counts__num">{dto.peer_count}</span> peers
		</span>
		<span class="comms-counts__sep" aria-hidden="true">·</span>
		<span class="comms-counts__stat">
			<span class="comms-counts__num">{dto.message_count}</span> messages
		</span>
		<span class="comms-counts__sep" aria-hidden="true">·</span>
		<span class="comms-counts__stat">
			<span class="comms-counts__num">{dto.fleet_size}</span> connected
		</span>
		<span class="comms-counts__window">last {dto.window_hours}h</span>
	{:else if unavailable}
		<span class="comms-counts__stat">peer counts not live yet</span>
	{:else}
		<span class="comms-counts__stat">loading peers…</span>
	{/if}
</div>

<style>
	.comms-counts {
		--edge: 6px;
		--aug-tl: var(--edge);
		--aug-br: var(--edge);
		--aug-border-all: 1px;
		--aug-border-bg: var(--border-subtle);
		display: inline-flex;
		align-items: center;
		gap: 8px;
		padding: 4px 10px;
		background: var(--surface-card);
		color: var(--text-2);
		font-family: var(--font-mono, monospace);
		font-size: max(11px, var(--text-floor, 0px));
	}

	.comms-counts--muted {
		color: var(--text-3);
	}

	.comms-counts__num {
		font-weight: 700;
		color: var(--text-1);
	}

	.comms-counts__sep {
		color: var(--text-3);
	}

	.comms-counts__window {
		margin-left: 4px;
		color: var(--text-3);
	}
</style>
