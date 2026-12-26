<script lang="ts">
	import Part from '$lib/components/decisions/Part.svelte';
	import { localTimes } from '$lib/decisions/format';

	/** The question of a check. A long one scrolls in itself, so that the lines to type stay in view. */
	interface Props {
		instructions: string;
	}

	const { instructions }: Props = $props();

	let room = $state(0);
	let height = $state(0);
	const scrolls = $derived(height > room + 1);
</script>

<div class="question" data-slot="check-question">
	<Part title="Question">
		<!-- svelte-ignore a11y_no_noninteractive_tabindex (a scroll area must take keys) -->
		<div
			class="question__scroll"
			tabindex={scrolls ? 0 : undefined}
			role={scrolls ? 'group' : undefined}
			aria-label={scrolls ? 'The question' : undefined}
			bind:clientHeight={room}
		>
			<p bind:clientHeight={height}>{localTimes(instructions)}</p>
		</div>
	</Part>
</div>

<style>
	.question,
	.question > :global([data-slot='decision-part']) {
		display: flex;
		flex-direction: column;
		min-height: 0;
	}
	.question .question__scroll {
		flex: 0 1 auto;
	}
	.question__scroll {
		max-height: 40vh;
		overflow-y: auto;
		scrollbar-width: thin;
		scrollbar-color: var(--border-strong) transparent;
	}
	.question__scroll:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.question__scroll > p {
		color: var(--text-strong);
		font-size: var(--text-md);
		line-height: 1.55;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
</style>
