<script lang="ts">
	import { getContext, type Snippet } from 'svelte';
	import { Button } from '$lib/components/ui/button';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import { COLLAPSE_STORE_KEY } from '$lib/context-keys';
	import { createCollapseStore, type CollapseStore } from '$lib/stores/collapseState.svelte';

	interface Props {
		/** Stable key: the open or closed choice is remembered in localStorage under it. */
		id: string;
		label: string;
		meta: string;
		/** Rows that arrived while the page was open and wait for the operator. */
		held?: number;
		onShowHeld?: () => void;
		defaultOpen?: boolean;
		/** A link asks for a row of this band: it opens, and the remembered choice stays as it was. */
		requestOpen?: boolean;
		children: Snippet;
	}

	const {
		id,
		label,
		meta,
		held = 0,
		onShowHeld,
		defaultOpen = true,
		requestOpen = false,
		children
	}: Props = $props();

	const store: CollapseStore =
		getContext<CollapseStore | undefined>(COLLAPSE_STORE_KEY) ?? createCollapseStore();
	const key = $derived(`wright:band:${id}`);
	const chosen = $derived(store.isExpanded(key, defaultOpen));
	let opened = $state(false);
	const open = $derived(chosen || opened);

	$effect(() => {
		if (requestOpen) opened = true;
	});

	function toggle(): void {
		if (chosen || !opened) store.toggle(key);
		opened = false;
	}
</script>

<section class="wright-band" data-slot="wright-band" aria-label={label}>
	<div class="band-hd-wrap">
		<button
			type="button"
			class="band-hd"
			aria-expanded={open}
			aria-controls="wright-band-{id}"
			onclick={toggle}
		>
			<DisclosureMarker {open} />
			<span class="machine wright-band__label">{label}</span>
			<span class="band-hd__meta">{meta}</span>
		</button>
		{#if held > 0 && onShowHeld}
			<span class="wright-band__new">
				<Button variant="ghost" size="sm" onclick={onShowHeld}>{held} new</Button>
			</span>
		{/if}
	</div>
	{#if open}
		<div class="band-body" id="wright-band-{id}">
			{@render children()}
		</div>
	{/if}
</section>

<style>
	.wright-band__label {
		margin: 0;
		font-size: var(--text-xs);
		color: inherit;
	}

	.wright-band__new {
		align-self: center;
		flex: none;
		margin-right: var(--space-3);
		display: inline-flex;
		justify-content: flex-end;
	}
</style>
