<script lang="ts">
	import { TriangleAlert } from '@lucide/svelte';
	import { notRunOnText, type NotRunOn } from '$lib/api/settings';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import { cn } from '$lib/utils';

	/**
	 * The one line under a saved model setting that names the machines it will not be used on,
	 * from the save's `not_run_on`. Draws nothing when every machine can run the value.
	 */
	interface Props {
		rows: NotRunOn[] | undefined;
		lead?: string;
		class?: string;
	}

	const { rows, lead, class: className }: Props = $props();

	const text = $derived(notRunOnText(rows, lead));
</script>

{#if text !== null}
	<p class={cn('not-run-on', className)} data-slot="not-run-on" role="status">
		<StatusMark icon={TriangleAlert} tone="warning" label={text} />
	</p>
{/if}

<style>
	.not-run-on {
		margin: 4px 0 0;
	}
	.not-run-on :global([data-slot='status-mark']) {
		align-items: flex-start;
		font-family: inherit;
		font-size: max(12px, var(--text-floor, 0px));
		line-height: 1.55;
	}
</style>
