<script lang="ts">
	import { formatCount, NO_VALUE } from '$lib/decisions/format';

	/** How many more cases were right after a training. */
	interface Props {
		gain: number | null;
	}

	const { gain }: Props = $props();
	const tone = $derived(gain === null || gain === 0 ? 'none' : gain > 0 ? 'better' : 'worse');
	const text = $derived.by(() => {
		if (gain === null) return NO_VALUE;
		if (gain === 0) return '0';
		return `${gain > 0 ? '+' : '−'}${formatCount(Math.abs(gain))}`;
	});
</script>

<span class="gain" data-tone={tone}>{text}</span>

<style>
	.gain {
		color: var(--text-3);
		white-space: nowrap;
	}
	.gain[data-tone='better'] {
		color: var(--status-success-fg);
	}
	.gain[data-tone='worse'] {
		color: var(--status-danger-fg);
	}
</style>
