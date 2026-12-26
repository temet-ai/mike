<!--
@component
Says that pairs of projects are kept back for a blind check, and nothing about what mike makes of them.
Showing them ends that for every pair kept back now, on every machine, so it asks first. Afterwards it
says in the same place that the list is whole.
-->
<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import * as Dialog from '$lib/components/ui/dialog';

	interface Props {
		/** At least this many pairs are kept back; mike counts only those it compared for this list. */
		count: number;
		/** They have been shown on this visit. */
		shown: boolean;
		/** How many duplicates the list above holds. */
		listed: number;
		/** Shows them and ends the hold. Null when that is done, else the sentence that says why not. */
		onShow: () => Promise<string | null>;
	}

	const { count, shown, listed, onShow }: Props = $props();

	let open = $state(false);
	let busy = $state(false);
	let refusal = $state<string | null>(null);
	let line = $state<HTMLElement | null>(null);

	const waiting = $derived(count > 0);
	const held = $derived(
		count === 1
			? 'At least 1 pair of projects is kept back for a blind check, whether or not it is a duplicate.'
			: `At least ${count} pairs of projects are kept back for a blind check, whether or not they are duplicates.`
	);

	function ask(): void {
		refusal = null;
		open = true;
	}

	async function show(): Promise<void> {
		if (busy) return;
		busy = true;
		refusal = await onShow();
		busy = false;
		if (refusal === null) open = false;
	}

	/** The button that opened the dialog is gone once the pairs are shown. */
	function returnFocus(event: Event): void {
		if (waiting) return;
		event.preventDefault();
		line?.focus({ preventScroll: true });
	}
</script>

<div class="php" data-slot="project-held-pairs">
	<p class="php-line" tabindex="-1" bind:this={line} role="status">
		{#if waiting}
			{held}
		{:else if shown}
			No pair is kept back any more. {listed > 0
				? 'The list shows all that mike suggests for now.'
				: 'mike suggests no duplicates for now.'}
		{/if}
	</p>
	{#if waiting}
		<Button variant="outline" onclick={ask}>Show them anyway</Button>
	{/if}
</div>

<Dialog.Root bind:open>
	<Dialog.Content class="sm:max-w-lg" onCloseAutoFocus={returnFocus}>
		<Dialog.Header>
			<Dialog.Title>Show the pairs kept back?</Dialog.Title>
			<Dialog.Description>
				No pair kept back now can be used for a blind check after this, in any project and on any
				machine. If a check of one of them is open, its answer no longer counts. This cannot be
				undone. Pairs that mike finds later can be kept back again.
			</Dialog.Description>
		</Dialog.Header>
		<p class="php-refusal">
			{#if refusal !== null}<span role="alert">{refusal}</span>{/if}
		</p>
		<Dialog.Footer>
			<Button variant="outline" onclick={() => (open = false)}>Keep them back</Button>
			<Button aria-disabled={busy} aria-busy={busy} onclick={() => void show()}>Show them</Button>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>

<style>
	.php {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		box-sizing: border-box;
		/* As high as with its button, which goes once the pairs are shown. */
		min-block-size: calc(var(--control-h) + 2 * var(--space-2));
		padding: var(--space-2) 0;
	}
	.php-line {
		margin: 0;
		min-width: 0;
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.php-line:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	/* Two lines are held, so a refusal does not move the buttons. */
	.php-refusal {
		margin: 0;
		min-block-size: 2lh;
		font-size: var(--text-xs);
		line-height: 1.4;
		color: var(--status-danger-fg);
		overflow-wrap: anywhere;
	}
</style>
