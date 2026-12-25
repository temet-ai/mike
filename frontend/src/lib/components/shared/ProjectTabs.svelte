<!--
@component
A list of projects down the left and the chosen project's content beside it, for a page that shows
one project at a time. The list scrolls by itself: it is never taller than the content beside it or
than the window, and it stays in view while the content scrolls. The chosen project is always in
view in the list, also when a link opened the page on the last one.
-->
<script module lang="ts">
	export interface ProjectTab {
		uuid: string;
		path: string;
		/** One line under the name, such as how many items wait for the user. */
		note: string;
	}
</script>

<script lang="ts">
	import type { Snippet } from 'svelte';
	import * as Tabs from '$lib/components/ui/tabs';
	import { projectNames } from '$lib/projectNames.svelte';

	interface Props {
		projects: ProjectTab[];
		selected: string | null;
		onSelect: (uuid: string) => void;
		/** The content of the selected project. */
		children: Snippet;
	}

	const { projects, selected, onSelect, children }: Props = $props();

	let side = $state<HTMLElement | null>(null);
	let list = $state<HTMLElement | null>(null);
	let shown: string | null = null;

	// Names arrive after the first paint and can change a row's height.
	const names = $derived(projects.map((p) => projectNames.label(p.path)).join('\n'));

	/** Ends the list at the foot of the window, wherever the page above it leaves it. */
	function fitList(): void {
		if (!side) return;
		side.style.setProperty('--pjt-at', `${side.getBoundingClientRect().top}px`);
	}

	/** Scrolls the list alone, where `scrollIntoView` would move the page as well. */
	function revealSelected(within: HTMLElement): void {
		const tab = within.querySelector<HTMLElement>(
			'[data-slot="tabs-trigger"][data-state="active"]'
		);
		if (!tab) return;
		const area = within.getBoundingClientRect();
		const row = tab.getBoundingClientRect();
		if (row.top >= area.top && row.bottom <= area.bottom) return;
		within.scrollTop += (row.top + row.bottom - area.top - area.bottom) / 2;
	}

	$effect(() => {
		void names;
		if (!side || !list) return;
		const changed = shown !== null && shown !== selected;
		shown = selected;
		// A project chosen while the last one was scrolled down starts at its top.
		const above = parseFloat(getComputedStyle(list).top) - side.getBoundingClientRect().top;
		if (changed && above > 0) window.scrollBy({ top: -above, behavior: 'instant' });
		fitList();
		revealSelected(list);
	});
</script>

<svelte:window onscroll={fitList} onresize={fitList} />

<Tabs.Root bind:value={() => selected ?? '', onSelect} orientation="vertical" class="pjt">
	<div class="pjt-side" bind:this={side}>
		<Tabs.List bind:ref={list} aria-label="Projects" class="pjt-list">
			{#each projects as p (p.uuid)}
				<Tabs.Trigger value={p.uuid} class="pjt-project">
					<span>{projectNames.label(p.path)}</span>
					<span>{p.note}</span>
				</Tabs.Trigger>
			{/each}
		</Tabs.List>
	</div>
	{#each projects as p (p.uuid)}
		<Tabs.Content value={p.uuid} class="pjt-main">
			{#if p.uuid === selected}
				{@render children()}
			{/if}
		</Tabs.Content>
	{/each}
</Tabs.Root>

<style>
	:global(.pjt) {
		/* The 44px bar stays at the top of the window. */
		--pjt-top: calc(44px + var(--space-4));
		display: grid;
		grid-template-columns: 20rem minmax(0, 1fr);
		gap: var(--space-5);
	}
	/* `contain: size` keeps the list out of the row's height, so the content alone sets it. */
	.pjt-side {
		contain: size;
		min-block-size: 16rem;
	}
	:global(.pjt-list.pjt-list) {
		position: sticky;
		top: var(--pjt-top);
		display: flex;
		flex-direction: column;
		align-items: stretch;
		gap: var(--space-1);
		width: auto;
		height: auto;
		max-block-size: min(
			100%,
			max(12rem, 100dvh - max(var(--pjt-top), var(--pjt-at, 0px)) - var(--space-4))
		);
		padding: var(--space-2);
		overflow-y: auto;
		scrollbar-width: thin;
		scrollbar-color: var(--border-strong) transparent;
		background: var(--surface-card);
		border: 1px solid var(--border-default);
	}
	:global(.pjt-project.pjt-project) {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-1);
		height: auto;
		padding-block: var(--space-2);
		text-align: start;
		white-space: normal;
		overflow-wrap: anywhere;
	}
	:global(.pjt-main) {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		min-width: 0;
	}
</style>
