<script lang="ts">
	import { getContext, onMount } from 'svelte';
	import { SESSION_LIST_STORE_KEY, STATS_KEY, type StatsContext } from '$lib/context-keys';
	import type { SessionListStore } from '$lib/stores/sessions.svelte';
	import { deriveSessionActivity } from '$lib/sessionActivity';
	import { formatCount } from '$lib/time';
	import { shellState } from '$lib/stores/shellState.svelte';
	import PageTour, { type TourStep } from '$lib/components/shared/PageTour.svelte';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import EmptyStateOnboarding from '$lib/components/shared/EmptyStateOnboarding.svelte';
	import PulseStrip from '$lib/components/home/PulseStrip.svelte';
	import NowBand from '$lib/components/home/NowBand.svelte';
	import CapabilityBanner from '$lib/components/home/CapabilityBanner.svelte';
	import DestinationGroup from '$lib/components/home/DestinationGroup.svelte';
	import DestinationCard from '$lib/components/home/DestinationCard.svelte';
	import { seamMarkersAction } from '$lib/actions/seamMarkers';
	import { Button } from '$lib/components/ui/button';
	import { Compass } from '@lucide/svelte';
	import { revealSections } from '$lib/actions/reveal';
	import ScheduledJobsPanel from '$lib/components/home/ScheduledJobsPanel.svelte';
	import { NAV, type NavHref } from '$lib/components/shell/destinationNav';
	import { HOME_CARDS } from '$lib/components/home/homeCards';

	const sessionStore = getContext<SessionListStore>(SESSION_LIST_STORE_KEY);
	const statsCtx = getContext<StatsContext>(STATS_KEY);

	function openHelp(): void {
		shellState.helpDrawerOpen = true;
	}

	/** One figure per card, each from one request; "—" until it arrives or when it fails. */
	let figures = $state<Partial<Record<NavHref, string>>>({});
	onMount(() => {
		for (const card of HOME_CARDS) {
			if (!card.load) continue;
			card
				.load()
				.then((value) => (figures[card.href] = value))
				.catch(() => (figures[card.href] = '—'));
		}
	});

	let now = $state(Date.now());
	onMount(() => {
		const id = setInterval(() => {
			now = Date.now();
		}, 1_000);
		return () => clearInterval(id);
	});

	const sessions = $derived(sessionStore?.sessions ?? []);
	const sessionsLoading = $derived(sessionStore?.loading ?? false);
	const hasMoreSessions = $derived(sessionStore?.hasMore ?? false);
	const stats = $derived(statsCtx?.value ?? null);

	const activeCount = $derived.by(() => {
		if (!sessionStore) return 0;
		let count = 0;
		for (const s of sessions) {
			const wsEvent = sessionStore.latestWsEventForSession(s.id);
			if (deriveSessionActivity(s, wsEvent, now).isActive) count += 1;
		}
		return count;
	});

	/** The sidebar's groups and names; only the pages with a figure get a card. */
	const homeGroups = $derived(
		NAV.map((group) => ({
			caption: group.caption,
			accent: group.accent,
			cards: group.items.flatMap((item) => {
				const card = HOME_CARDS.find((c) => c.href === item.href);
				if (!card) return [];
				const value =
					card.href === '/sessions'
						? `${formatCount(sessions.length)}${hasMoreSessions ? '+' : ''}`
						: (figures[card.href] ?? '—');
				return [
					{ href: item.href, label: item.label, value, statLabel: card.statLabel, how: card.how }
				];
			})
		})).filter((g) => g.cards.length > 0)
	);

	const isColdStart = $derived(
		stats !== null && !sessionsLoading && stats.request_count === 0 && sessions.length === 0
	);

	let tourOpen = $state(false);

	onMount(() => {
		if (new URLSearchParams(window.location.search).get('tour') === '1') tourOpen = true;
	});

	const HOME_TOUR_STEPS: TourStep[] = [
		{
			target: '[data-slot="pulse-strip"]',
			title: 'The live pulse',
			body: 'Uptime, requests captured, stored sessions and open streams, updated as traffic passes through. Click the strip to open the full session list.'
		},
		{
			target: '[data-slot="now-band"]',
			title: 'Sessions running now',
			body: 'Only the sessions active right now, grouped by project. Open a row to read its turns as they arrive.'
		},
		{
			target: '[data-slot="destination-group"][data-accent="overview"]',
			title: 'Overview: projects and sessions',
			body: 'Every captured project and session, with a count. Each card opens its page.'
		},
		{
			target: '[data-slot="destination-group"][data-accent="levers"]',
			title: 'Levers: change the traffic',
			body: 'Filters rewrite requests on the wire and steerers correct sessions that drift. Dry-run a filter against captured traffic before you turn it on.'
		},
		{
			target: '[data-slot="destination-group"][data-accent="insight"]',
			title: 'Insight: read what happened',
			body: 'Prompts, agents and tools seen in captured traffic. These pages only read; nothing here changes a request.'
		},
		{
			target: '[data-slot="destination-group"][data-accent="system"]',
			title: 'System: skills and proposals',
			body: 'What mike has written for you to review. Hover a card for How it works; replay this tour any time from Take a tour.'
		}
	];
</script>

<svelte:head>
	<title>Home — mike</title>
</svelte:head>

{#if isColdStart}
	<section
		class="col detail flex min-h-0 flex-1 flex-col items-center gap-4 overflow-y-auto px-6 pt-4"
		aria-label="Home"
		data-slot="home-cold-start"
		use:revealSections
	>
		<h1 class="sr-only">Home</h1>
		<CapabilityBanner />
		<div class="flex min-h-0 flex-1 items-center">
			<EmptyStateOnboarding onOpenHelp={openHelp} />
		</div>
	</section>
{:else}
	<section
		class="home-page flex min-h-0 flex-1 flex-col gap-6 overflow-y-auto px-6 py-5"
		aria-label="Home"
		data-slot="home-page"
		use:revealSections
	>
		<div data-reveal>
			<PageIntro title="Home" level="h1">
				{#snippet actions()}
					<Button variant="outline" onclick={() => (tourOpen = true)}>
						<Compass class="size-4" aria-hidden="true" />
						Take a tour
					</Button>
				{/snippet}
			</PageIntro>
		</div>

		<CapabilityBanner />

		<PulseStrip
			uptimeSeconds={stats?.uptime_seconds ?? null}
			requestCount={stats?.request_count ?? null}
			sessionsStored={sessions.length}
			{hasMoreSessions}
			activeStreams={stats?.active_streams ?? null}
			activeSessionsCount={activeCount}
		/>

		<ScheduledJobsPanel {now} />

		<div class="home-groups" use:seamMarkersAction>
			{#if sessionStore}
				<NowBand {sessionStore} {now} />
			{/if}

			{#each homeGroups as group (group.caption)}
				<DestinationGroup
					accent={group.accent}
					columns={Math.min(4, Math.max(2, group.cards.length)) as 2 | 3 | 4}
					title={group.caption}
				>
					{#each group.cards as card (card.href)}
						<DestinationCard
							group={group.accent}
							tag={card.label}
							stat={{ value: card.value, label: card.statLabel }}
							href={card.href}
							howItWorksHref={card.how}
						/>
					{/each}
				</DestinationGroup>
			{/each}
		</div>
	</section>

	<PageTour bind:open={tourOpen} steps={HOME_TOUR_STEPS} label="Home tour" />
{/if}

<style>
	.home-groups {
		display: flex;
		flex-direction: column;
		gap: 0;
	}
	.home-groups > :global(.dg:not(:last-child)),
	.home-groups > :global(.now-band:not(:last-child)) {
		--aug-bl: 0px;
		--aug-br1: 0px;
		--aug-br2: 0px;
	}
	.home-groups > :global(.dg:not(:first-child)),
	.home-groups > :global(.now-band:not(:first-child)) {
		--aug-tl: 0px;
		--aug-tr1: 0px;
		--aug-tr2: 0px;
	}
</style>
