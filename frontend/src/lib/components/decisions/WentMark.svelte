<script lang="ts">
	import { CircleCheck, CircleMinus, CircleX } from '@lucide/svelte';
	import type { ModelRun } from '$lib/api/decisions';
	import { StatusMark } from '$lib/components/ui/status-mark';

	/** What came of a training. */
	interface Props {
		went: ModelRun['went'];
	}

	const { went }: Props = $props();
</script>

{#if went === 'live'}
	<StatusMark icon={CircleCheck} label="Put in use" tone="success" />
{:else if went === 'failed'}
	<StatusMark icon={CircleX} label="Failed" tone="danger" />
{:else}
	<StatusMark icon={CircleMinus} label="Not put in use" tone="quiet" />
{/if}
