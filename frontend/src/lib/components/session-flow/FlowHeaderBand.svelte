<script lang="ts">
	import type { ResolvedPathname } from '$app/types';
	import { Button } from '$lib/components/ui/button';
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import Badge from '$lib/components/shared/Badge.svelte';

	let {
		embedded = false,
		loading = false,
		sessionId,
		peerId,
		startedAt,
		agentCount,
		title,
		timelineHref,
		stale = false,
		staleReasons = []
	}: {
		embedded?: boolean;
		loading?: boolean;
		sessionId: string;
		peerId: string | null;
		startedAt: string | null;
		agentCount: number;
		title: string | null;
		timelineHref: ResolvedPathname;
		stale?: boolean;
		staleReasons?: readonly string[];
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
		`${agentCount} ${agentCount === 1 ? 'DELEGATED AGENT' : 'DELEGATED AGENTS'}`
	);
	const identityLine = $derived(
		`${sessionId}${peerId ? ` + peer ${peerId}` : ''} · ${formatDateDDMonYYYY(startedAt)} · ${agentsLabel}`
	);
</script>

<SectionCard
	title="Session flow"
	bordered={false}
	expandable={false}
	description={embedded ? undefined : (title ?? undefined)}
>
	{#snippet headerActions()}
		<span class="flow-header-band__meta"
			>{embedded ? agentsLabel : identityLine}</span
		>
		<span class="flow-header-band__loading" role="status" aria-live="polite">
			<span class:invisible={!loading}>Loading flow data…</span>
		</span>
		<span class:invisible={!stale}
			><Badge variant="chip-warning" title={staleReasons.join(' · ')}>STALE</Badge></span
		>
		{#if !embedded}<Button variant="outline" size="sm" href={timelineHref}>Timeline ↗</Button>{/if}
	{/snippet}
	<p>This band has no body.</p>
</SectionCard>

<style>
	.flow-header-band__meta {
		font-family: var(--font-mono);
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.flow-header-band__loading {
		font-family: var(--font-mono);
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-3);
		white-space: nowrap;
	}
</style>
