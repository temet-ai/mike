<script lang="ts">
	import type { Snippet } from 'svelte';
	import TitleHint from '$lib/components/shared/TitleHint.svelte';

	/** One part of a panel: its heading, help beside it, and what it holds. */
	interface Props {
		title: string;
		help?: string;
		id?: string;
		/** The content runs to the panel's edges, for a table with its own padding. */
		flush?: boolean;
		/** Buttons at the right end of the heading, which stays as high as without them. */
		actions?: Snippet;
		children: Snippet;
	}

	const { title, help, id, flush = false, actions, children }: Props = $props();
	const uid = $props.id();
</script>

<section
	class="part"
	data-slot="decision-part"
	{id}
	aria-labelledby="{uid}-title"
	data-flush={flush ? '' : undefined}
>
	<div class="part__head">
		<h2 class="machine part__title" id="{uid}-title">{title}</h2>
		{#if help}<TitleHint text={help} {title} size={12} />{/if}
		{#if actions}<div class="part__actions">{@render actions()}</div>{/if}
	</div>
	{@render children()}
</section>

<style>
	.part {
		min-width: 0;
		padding: var(--space-4);
		scroll-margin-top: 60px;
	}
	.part[data-flush] {
		padding-inline: 0;
		padding-bottom: 0;
	}
	.part[data-flush] > .part__head {
		padding-inline: var(--space-4);
	}
	.part__head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin-bottom: var(--space-3);
	}
	.part__actions {
		display: flex;
		gap: var(--space-2);
		margin-block: calc(-1 * var(--space-2));
		margin-left: auto;
	}
	.part__title {
		margin: 0;
		color: var(--text-1);
		font-size: var(--text-xs);
		font-variant-numeric: lining-nums;
	}
	/* Tables in a part line up with its heading. */
	.part:not([data-flush]) {
		--dt-edge-x: 0px;
		--dt-cell-x: var(--space-2);
	}
	/* Weak on purpose: whatever stands in the part sets its own spacing. */
	:global(:where([data-slot='decision-part']) p) {
		margin: 0;
	}
	.part :global([data-slot='status-mark']) {
		line-height: inherit;
	}
</style>
