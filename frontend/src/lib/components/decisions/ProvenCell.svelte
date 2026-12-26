<script lang="ts">
	import type { Share } from '$lib/api/decisions';
	import { RateCell } from '$lib/components/ui/rate-cell';
	import { formatCount, NO_VALUE } from '$lib/decisions/format';

	interface Props {
		/** Cases checked against something other than a model. Undefined when this mike does not send it. */
		share?: Share;
	}

	const { share }: Props = $props();
</script>

{#if share === undefined}
	<span class="proven proven--unsent" data-slot="proven-cell">{NO_VALUE}</span>
{:else if share.total > 0}
	<RateCell
		right={share.right}
		total={share.total}
		asked
		title="{formatCount(share.right)} of {formatCount(share.total)} proven right"
	/>
{:else}
	<span class="proven" data-slot="proven-cell">
		<span class="sr-only">No proven cases yet</span>
		<span aria-hidden="true">0 cases</span>
	</span>
{/if}

<style>
	/* The dashed line stands where RateCell draws its bar. */
	.proven {
		position: relative;
		display: flex;
		align-items: center;
		justify-content: flex-end;
		box-sizing: border-box;
		min-height: var(--control-h);
		padding-inline: var(--space-2);
		color: var(--text-3);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		white-space: nowrap;
	}
	.proven:not(.proven--unsent)::after {
		content: '';
		position: absolute;
		inset: auto var(--space-2) 5px;
		border-bottom: 1px dashed var(--border-strong);
	}
</style>
