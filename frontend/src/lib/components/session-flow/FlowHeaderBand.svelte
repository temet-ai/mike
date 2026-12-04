<script lang="ts">
	import type { ResolvedPathname } from '$app/types';
	import { Button } from '$lib/components/ui/button';
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import type { FlowPartialLoad } from '$lib/session-flow/sessionFlowStore.svelte';
	import Badge from '$lib/components/shared/Badge.svelte';

	let {
		embedded = false,
		loading = false,
		sessionId,
		peerId,
		startedAt,
		agentCount,
		undispatchedCount = 0,
		title,
		timelineHref,
		partial = null
	}: {
		embedded?: boolean;
		loading?: boolean;
		sessionId: string;
		peerId: string | null;
		startedAt: string | null;
		/** Agents whose dispatch is recorded. */
		agentCount: number;
		/** Agents found with no recorded dispatch; not counted as dispatched. */
		undispatchedCount?: number;
		title: string | null;
		timelineHref: ResolvedPathname;
		partial?: FlowPartialLoad | null;
	} = $props();

	function formatDateDDMonYYYY(iso: string | null): string {
		if (!iso) return 'Unknown date';
		const d = new Date(iso);
		if (Number.isNaN(d.getTime())) return 'Unknown date';
		const day = d.getDate();
		const month = d.toLocaleDateString('en-US', { month: 'short' });
		return `${day} ${month} ${d.getFullYear()}`;
	}

	const agentsLabel = $derived(
		`${agentCount} ${agentCount === 1 ? 'AGENT' : 'AGENTS'} DISPATCHED` +
			(undispatchedCount > 0 ? ` · ${undispatchedCount} WITH NO DISPATCH FOUND` : '')
	);
	const identityLine = $derived(
		`${sessionId}${peerId ? ` + peer ${peerId}` : ''} · ${formatDateDDMonYYYY(startedAt)} · ${agentsLabel}`
	);
</script>

<SectionCard
	title="Session flow"
	bordered={false}
	expandable={false}
	headerNowrap
	description={embedded ? undefined : (title ?? undefined)}
>
	{#snippet headerActions()}
		<span class="flow-header-band__meta">{embedded ? agentsLabel : identityLine}</span>
		<span class="flow-header-band__status">
			<span class="flow-header-band__loading" role="status" aria-live="polite">
				<span class:invisible={!loading}>Loading flow data…</span>
			</span>
			{#if partial}
				<Badge variant="chip-warning" title={partial.reasons.join(' · ')}>
					PARTLY LOADED · {partial.complete} OF {partial.total} RECORD TYPES
				</Badge>
			{/if}
		</span>
		{#if !embedded}
			<span class="flow-header-band__tag">
				<Button variant="outline" size="sm" href={timelineHref}>Timeline ↗</Button>
			</span>
		{/if}
	{/snippet}
	<p>This band has no body.</p>
</SectionCard>

<style>
	.flow-header-band__meta {
		font-family: var(--font-mono);
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-2);
		flex: 1 1 0;
		min-width: 0;
		text-align: right;
	}
	/* Loading text and the partial-load badge share one cell, so neither moves the row. */
	.flow-header-band__status {
		display: grid;
		flex: none;
		justify-items: end;
		align-items: center;
	}
	.flow-header-band__status > * {
		grid-area: 1 / 1;
	}
	.flow-header-band__tag {
		flex: none;
	}
	.flow-header-band__loading {
		font-family: var(--font-mono);
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-3);
		white-space: nowrap;
	}
</style>
