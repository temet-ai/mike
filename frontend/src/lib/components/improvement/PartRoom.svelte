<!--
@component
Keeps the room of one part of "What the judge did" until its content is there: the height it had
when it was last drawn in the same number of columns (`partRoom.ts`), so nothing under it moves
while it loads. One that failed keeps it too, unless it is taller than the screen: what is under it
is out of sight then, and a long gap would hide it. Once the part has arrived it takes its own
height, kept for the next visit.
-->
<script lang="ts">
	import { untrack, type Snippet } from 'svelte';
	import { keepRoom, roomFor, type Columns, type RoomPart } from './partRoom';

	interface Props {
		part: RoomPart;
		columns: Columns;
		arrived: boolean;
		failed: boolean;
		children: Snippet;
	}

	const { part, columns, arrived, failed, children }: Props = $props();

	const room = $derived(roomFor(part, columns));
	const keepsRoom = $derived(!arrived && !(failed && room > window.innerHeight));
	let element = $state<HTMLElement | null>(null);

	// Only the height it arrives with is kept, not one from a row the operator opened.
	$effect(() => {
		const drawn = element;
		if (!arrived || drawn === null) return;
		const observer = new ResizeObserver(() => {
			keepRoom(
				part,
				untrack(() => columns),
				drawn.getBoundingClientRect().height
			);
			observer.disconnect();
		});
		observer.observe(drawn);
		return () => observer.disconnect();
	});
</script>

<div
	bind:this={element}
	class="part-room"
	style:min-block-size={keepsRoom ? `${room}px` : undefined}
	data-part={part}
>
	{@render children()}
</div>

<style>
	.part-room {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
	}
	.part-room > :global(.edge) {
		flex: 1 0 auto;
	}
	/* The frame grows to fill the room; its bands stay at the top. */
	.part-room > :global(.edge > *) {
		flex: none;
	}
</style>
