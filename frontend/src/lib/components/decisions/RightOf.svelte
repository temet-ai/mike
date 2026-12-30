<script lang="ts">
	import { formatCount, NO_VALUE } from '$lib/decisions/format';

	/** "134 of 182", with the total in a quieter tone. */
	interface Props {
		right?: number;
		cases: number;
	}

	const { right, cases }: Props = $props();
</script>

{#if right === undefined}
	{NO_VALUE}
{:else}
	<span class="right-of">
		{formatCount(right)} <span class="right-of__cases">of {formatCount(cases)}</span>
	</span>
{/if}

<style>
	.right-of {
		white-space: nowrap;
	}
	.right-of__cases {
		color: var(--text-3);
	}
</style>
