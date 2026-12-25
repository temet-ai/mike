<script module lang="ts">
	import { expect, within } from 'storybook/test';

	/** The window the pages are checked at; sb-test would open them at 1200. */
	export const PAGE_VIEWPORT = {
		parameters: {
			layout: 'fullscreen',
			viewport: {
				options: {
					page: {
						name: 'Page, 1440',
						styles: { width: '1440px', height: '900px' },
						type: 'desktop'
					}
				}
			}
		},
		globals: { viewport: { value: 'page', isRotated: false } }
	};

	/** The page starts where the navigation ends and takes the rest of the window. */
	export async function expectBesideNav(canvasElement: HTMLElement): Promise<void> {
		const nav = within(canvasElement)
			.getByRole('navigation', { name: 'Destinations' })
			.getBoundingClientRect();
		const page = canvasElement
			.querySelector('[data-slot="route-content"] > section')!
			.getBoundingClientRect();
		await expect(nav.width).toBe(260);
		await expect(page.left).toBe(nav.right);
		// The body scrolls, so its width leaves out the scrollbar where one takes room.
		await expect(page.right).toBe(document.body.clientWidth);
	}
</script>

<script lang="ts">
	import { setContext, type Snippet } from 'svelte';
	import DestinationNav from '$lib/components/shell/DestinationNav.svelte';
	import { COLLAPSE_STORE_KEY } from '$lib/context-keys';
	import { createCollapseStore } from '$lib/stores/collapseState.svelte';

	/**
	 * A route's page in the cell the app gives it: beside the navigation, scrolling with the window,
	 * with the store its panels open and close through.
	 */
	let { children }: { children: Snippet } = $props();

	setContext(COLLAPSE_STORE_KEY, createCollapseStore());
</script>

<div class="app">
	<div class="nav-slot"><DestinationNav /></div>
	<main class="route-content" data-slot="route-content">
		{@render children()}
	</main>
</div>

<style>
	/* No top bar here, so the navigation sticks to the top of the window. */
	.nav-slot {
		top: 0;
	}
	/* The root layout scopes these rules to itself, so its cell is repeated here. */
	.route-content {
		display: flex;
		flex-direction: column;
		min-width: 0;
		min-height: calc(100vh - 44px);
		overflow-x: clip;
	}
</style>
