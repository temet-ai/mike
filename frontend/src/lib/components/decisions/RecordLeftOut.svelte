<script lang="ts">
	import type { RecordDetail } from '$lib/api/decisions';
	import { NO_VALUE } from '$lib/decisions/format';
	import Part from './Part.svelte';

	/** What the model could not be shown, and why. */
	interface Props {
		record: Pick<RecordDetail, 'missing' | 'cut'>;
	}

	const { record }: Props = $props();

	const leftOut = $derived([
		...(record.cut ?? []).map((item) => ({ item, why: 'cut to fit' })),
		...(record.missing ?? []).map((item) => ({ item, why: 'not available' }))
	]);
	/** Older decisions carry no note of what was left out, which is not the same as nothing. */
	const leftOutText = $derived.by(() => {
		if (record.cut === undefined && record.missing === undefined) return NO_VALUE;
		if (record.cut === null && record.missing === null)
			return 'This was recorded before mike noted what it left out.';
		return 'Nothing was left out.';
	});
</script>

<Part title="Left out">
	{#if leftOut.length > 0}
		<ul>
			{#each leftOut as entry (`${entry.why}/${entry.item}`)}
				<li>{entry.item} <span class="quiet">{entry.why}</span></li>
			{/each}
		</ul>
	{:else}
		<p class="quiet">{leftOutText}</p>
	{/if}
</Part>

<style>
	ul {
		margin: 0;
		padding: 0;
		list-style: none;
		color: var(--text-1);
		font-size: var(--text-sm);
		line-height: 1.6;
		overflow-wrap: anywhere;
	}
	.quiet {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
