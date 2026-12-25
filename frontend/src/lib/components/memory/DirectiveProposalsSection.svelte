<!--
@component
Every open standing-directive proposal, one `DirectiveProposalCard` each, a page at a time.

Two modes, same markup: pass `proposals` (and `loading` while a page's own request has not
answered, e.g. `/sessions/improvement`'s "Waiting for you" grid) and this component renders it
as-is with no fetch of its own; `emptyText` unset means an empty result renders nothing (the grid handles
"nothing waiting" itself), and `emptyText` set means it renders that text instead. Omit `proposals` (the `/memory` page's own
usage) and the component fetches and owns its own loading/empty state, `emptyText` defaulting
to "No open proposals." — this is the one context where an onMount fetch is fine, since `/memory`
has no page-level `load()` for this data and no layout-shift contract to keep.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { listProposals } from '$lib/api/directiveProposals';
	import type { DirectiveProposal } from '$lib/api/directiveProposals';
	import DirectiveProposalCard from './DirectiveProposalCard.svelte';
	import MemorySection from './MemorySection.svelte';
	import { DIRECTIVES_PER_PAGE, pageCountOf } from './listPages';
	import PartPlaceholder from '$lib/components/improvement/PartPlaceholder.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import ListOrderSelect from '$lib/components/shared/ListOrderSelect.svelte';
	import { chanceFor } from '$lib/suggestedOrder';
	import type { AcceptChances, ListOrder } from '$lib/suggestedOrder';

	interface Props {
		proposals?: DirectiveProposal[];
		loading?: boolean;
		error?: string | null;
		emptyText?: string;
		onDecided?: () => void;
		onRetry?: () => void;
		order?: ListOrder;
		suggestedAccept?: AcceptChances;
		onOrderChange?: (order: ListOrder) => void;
	}

	let {
		proposals: controlledProposals,
		loading = false,
		error: controlledError,
		emptyText,
		onDecided,
		onRetry,
		order: controlledOrder,
		suggestedAccept: controlledChances,
		onOrderChange
	}: Props = $props();

	const controlled = $derived(controlledProposals !== undefined);

	let fetchedProposals = $state<DirectiveProposal[]>([]);
	let fetchError = $state<string | null>(null);
	let fetching = $state(true);
	let ownOrder = $state<ListOrder>('default');
	let fetchedChances = $state<AcceptChances | undefined>(undefined);

	const order = $derived(controlled ? (controlledOrder ?? 'default') : ownOrder);
	const chances = $derived(controlled ? controlledChances : fetchedChances);
	const canOrder = $derived(controlled ? onOrderChange !== undefined : true);

	function changeOrder(next: ListOrder): void {
		picked = 1;
		if (controlled) {
			onOrderChange?.(next);
			return;
		}
		ownOrder = next;
		void load();
	}

	const proposals = $derived(controlled ? (controlledProposals ?? []) : fetchedProposals);

	let picked = $state(1);
	const page = $derived(Math.min(picked, pageCountOf(proposals.length, DIRECTIVES_PER_PAGE)));
	const shown = $derived(
		proposals.slice((page - 1) * DIRECTIVES_PER_PAGE, page * DIRECTIVES_PER_PAGE)
	);

	const loadError = $derived(controlled ? (controlledError ?? null) : fetchError);
	const isLoading = $derived((controlled ? loading : fetching) && proposals.length === 0);
	const resolvedEmptyText = $derived(emptyText ?? (controlled ? undefined : 'No open proposals.'));

	async function load(): Promise<void> {
		fetchError = null;
		fetching = true;
		try {
			const page = await listProposals('open', ownOrder);
			fetchedProposals = page.proposals ?? [];
			fetchedChances = page.suggested_accept;
		} catch (e) {
			fetchError = e instanceof Error ? e.message : String(e);
		} finally {
			fetching = false;
		}
	}

	function decided(): void {
		if (controlled) {
			onDecided?.();
		} else {
			void load();
		}
	}

	onMount(() => {
		if (!controlled) void load();
	});

	const showsNothing = $derived(
		proposals.length === 0 && !loadError && resolvedEmptyText === undefined
	);
</script>

{#if !showsNothing}
	<MemorySection
		title="Proposed standing directives"
		hint="Instructions you had to give more than once, and steps you confirmed were already authorised."
		total={loadError ? 0 : proposals.length}
		{page}
		perPage={DIRECTIVES_PER_PAGE}
		onPage={(next) => {
			picked = next;
		}}
		testId="directive-proposals"
	>
		{#if loadError}
			<LoadErrorBanner
				title="Could not load the proposed directives."
				detail={loadError}
				onRetry={controlled ? onRetry : load}
			/>
		{:else if isLoading}
			<PartPlaceholder label="Loading directives…" />
		{:else if proposals.length === 0}
			<p class="dps-empty">{resolvedEmptyText}</p>
		{:else}
			{#if canOrder}
				<ListOrderSelect {order} onChange={changeOrder} />
			{/if}
			<ul class="dps-list" role="list">
				{#each shown as p (p.id)}
					<li class="dps-item">
						<DirectiveProposalCard
							proposal={p}
							onDecided={decided}
							showChance={order === 'suggested'}
							chance={chanceFor(chances, p.id)}
						/>
					</li>
				{/each}
			</ul>
		{/if}
	</MemorySection>
{/if}

<style>
	.dps-empty {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.dps-list {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.dps-item {
		padding-block: var(--space-4);
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.dps-item:last-child {
		padding-bottom: 0;
	}
</style>
