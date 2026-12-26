<svelte:options namespace="svg" />

<script lang="ts">
	import type { TestKind } from '$lib/decisions/progress';

	/**
	 * A point of a learning curve, in the colour of its parent. The shape says what it was tested on:
	 * full for cases that stand for the point, half for a mix, an open square for anything else.
	 */
	interface Props {
		kind: TestKind;
		x: number;
		y: number;
		/** One larger, for the point under the pointer. */
		marked?: boolean;
	}

	const { kind, x, y, marked = false }: Props = $props();
	const r = $derived(marked ? 5.5 : 4.5);
</script>

<g class="marker" data-slot="progress-marker" data-kind={kind} transform="translate({x},{y})">
	{#if kind === 'whole'}
		<circle class="marker__room" r={r + 2} />
		<circle class="marker__full" {r} />
	{:else if kind === 'mixed'}
		<circle class="marker__room" r={r + 2} />
		<circle class="marker__line" r={r - 1} />
		<path class="marker__full" d="M{1 - r},0a{r - 1},{r - 1} 0 0 0 {2 * r - 2},0z" />
	{:else}
		<rect class="marker__room" x={-r - 2} y={-r - 2} width={2 * r + 4} height={2 * r + 4} />
		<rect class="marker__line" x={1 - r} y={1 - r} width={2 * r - 2} height={2 * r - 2} />
	{/if}
</g>

<style>
	.marker__room {
		fill: var(--surface-card);
	}
	.marker__full {
		fill: currentColor;
	}
	.marker__line {
		fill: var(--surface-card);
		stroke: currentColor;
		stroke-width: 2;
	}
</style>
