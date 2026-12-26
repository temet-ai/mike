<!--
@component
The parts of a decision with one question. How they stand is decided once, from their real heights and
before the first paint, so nothing moves while the page is read and no column ends far above the other.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import type { RecordDetail } from '$lib/api/decisions';
	import {
		arrange,
		SIDE_BY_SIDE,
		WITHOUT_FACTS,
		type PartHeights,
		type RecordPart
	} from '$lib/decisions/arrange';
	import PartRow from './PartRow.svelte';
	import RecordAnswers from './RecordAnswers.svelte';
	import RecordEvidence from './RecordEvidence.svelte';
	import RecordFacts from './RecordFacts.svelte';
	import RecordLeftOut from './RecordLeftOut.svelte';
	import RecordUse from './RecordUse.svelte';

	interface Props {
		record: RecordDetail;
	}

	const { record }: Props = $props();

	// The page mounts these parts anew for every decision.
	// svelte-ignore state_referenced_locally
	const hasFacts = !record.text_held;
	let placed = $state.raw(hasFacts ? SIDE_BY_SIDE : WITHOUT_FACTS);
	let root: HTMLElement;

	onMount(() => {
		const heightOf = (part: RecordPart) =>
			root.querySelector<HTMLElement>(`[data-part='${part}']`)?.offsetHeight ?? 0;
		const box = root.querySelector('[role="group"]');
		const heights: PartHeights = {
			facts: heightOf('facts'),
			allFacts: heightOf('facts') + (box === null ? 0 : box.scrollHeight - box.clientHeight),
			answers: heightOf('answers'),
			use: heightOf('use'),
			leftOut: heightOf('leftOut'),
			evidence: heightOf('evidence')
		};
		placed = arrange(heights, hasFacts);
	});
</script>

{#snippet part(name: RecordPart, wide: boolean)}
	<div class="part" data-part={name}>
		{#if name === 'facts'}
			<RecordFacts {record} filled={placed.filled} />
		{:else if name === 'answers'}
			<RecordAnswers {record} {wide} />
		{:else if name === 'use'}
			<RecordUse {record} />
		{:else if name === 'leftOut'}
			<RecordLeftOut {record} />
		{:else}
			<RecordEvidence later={record.later} />
		{/if}
	</div>
{/snippet}

<div class="parts" data-slot="record-parts" bind:this={root}>
	<PartRow>
		{#each [placed.left, placed.right] as side, i (i)}
			<div class="side">
				{#each side as name (name)}{@render part(name, false)}{/each}
			</div>
		{/each}
	</PartRow>
	{#each placed.wide as name (name)}{@render part(name, true)}{/each}
</div>

<style>
	.side {
		display: flex;
		flex-direction: column;
		min-width: 0;
	}
	.part {
		min-width: 0;
	}
	.side > .part + .part,
	.parts > .part {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	/* Facts in a scroll box take the height that the other side gives. */
	.part:has(> :global([data-filled])) {
		display: flex;
		flex: 1 1 0;
		flex-direction: column;
	}
</style>
