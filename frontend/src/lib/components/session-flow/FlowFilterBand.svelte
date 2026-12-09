<script lang="ts">
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import LegendFilter from '$lib/components/shared/LegendFilter.svelte';
	import { LEGEND_ENTRIES } from '$lib/session-flow/legendEntries';

	let {
		active = $bindable(),
		onChange
	}: {
		active: Set<string>;
		onChange?: (active: Set<string>) => void;
	} = $props();
</script>

<SectionCard
	title="Filter"
	bordered={false}
	titleTooltip="Every entry is a toggle. Drag on the timeline to select a range; selecting an item focuses it."
>
	<LegendFilter entries={LEGEND_ENTRIES} bind:active {onChange} />
</SectionCard>
