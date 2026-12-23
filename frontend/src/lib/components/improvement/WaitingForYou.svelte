<!--
@component
What is waiting on you, as two tabs with counts: Lessons and Directives. The tabs are always
rendered, even when every count is 0; each panel carries its own empty line. A count that is still
loading is a bar of the same width, and one that could not be loaded a dash. Pure layout over two
panels passed as snippets. The caller owns which tab is open (it keeps it in the URL).
-->
<script module lang="ts">
	export type WaitingTab = 'lessons' | 'directives';

	/** `null` when it could not be loaded. */
	export type WaitingCount = number | 'loading' | null;

	export interface WaitingCounts {
		lessons: WaitingCount;
		directives: WaitingCount;
	}

	export const WAITING_TABS: readonly WaitingTab[] = ['lessons', 'directives'];

	export function isWaitingTab(value: string | null): value is WaitingTab {
		return value !== null && (WAITING_TABS as readonly string[]).includes(value);
	}
</script>

<script lang="ts">
	import type { Snippet } from 'svelte';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import * as Tabs from '$lib/components/ui/tabs';

	interface Props {
		counts: WaitingCounts;
		tab: WaitingTab;
		lessons: Snippet;
		directives: Snippet;
	}

	let { counts, tab = $bindable(), lessons, directives }: Props = $props();
</script>

{#snippet countOf(count: WaitingCount)}
	<span class="wfy-count">
		{#if count === 'loading'}<Skeleton class="w-[2ch]" />{:else}{count ?? '—'}{/if}
	</span>
{/snippet}

<div class="wfy" data-slot="waiting-for-you">
	<Tabs.Root
		bind:value={
			() => tab,
			(v: string) => {
				if (isWaitingTab(v)) tab = v;
			}
		}
	>
		<div class="wfy-bar">
			<Tabs.List aria-label="What is waiting for you">
				<Tabs.Trigger value="lessons">
					Lessons{@render countOf(counts.lessons)}
				</Tabs.Trigger>
				<Tabs.Trigger value="directives">
					Directives{@render countOf(counts.directives)}
				</Tabs.Trigger>
			</Tabs.List>
		</div>
		<Tabs.Content value="lessons">{@render lessons()}</Tabs.Content>
		<Tabs.Content value="directives">{@render directives()}</Tabs.Content>
	</Tabs.Root>
</div>

<style>
	/* In a taller PartRoom the open panel's frame fills the room, and its bands stay at the top. */
	.wfy,
	.wfy > :global([data-slot='tabs']),
	.wfy :global([data-slot='tabs-content'][data-state='active']) {
		display: flex;
		flex: 1 0 auto;
		flex-direction: column;
		min-width: 0;
	}
	.wfy :global([data-slot='tabs-content'] > .edge) {
		flex: 1 0 auto;
	}
	.wfy :global([data-slot='tabs-content'] > .edge > *) {
		flex: none;
	}
	.wfy-bar {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		gap: var(--space-2) var(--space-4);
		border-bottom: var(--hairline) solid var(--border-subtle);
	}
	.wfy-bar :global([data-slot='tabs-list']) {
		border-bottom: 0;
	}
	.wfy-count {
		display: inline-block;
		min-width: 2ch;
		margin-left: var(--space-2);
		color: var(--text-2);
		text-align: right;
		font-variant-numeric: tabular-nums;
	}
</style>
