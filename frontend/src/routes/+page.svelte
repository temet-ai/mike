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
	import { getSkillProjects } from '$lib/api/skills';

	const sessionStore = getContext<SessionListStore>(SESSION_LIST_STORE_KEY);
	const statsCtx = getContext<StatsContext>(STATS_KEY);

	function openHelp(): void {
		shellState.helpDrawerOpen = true;
	}

	let skillsWaiting = $state('—');
	onMount(() => {
		getSkillProjects()
			.then((r) => (skillsWaiting = formatCount(r.waiting)))
			.catch(() => (skillsWaiting = '—'));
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
			target: '[data-slot="destination-group"][data-accent="insight"]',
			title: 'Insight: read what happened',
			body: 'Sessions, analysis, prompts, agents, tools and diagnostics. These pages only read captured traffic; nothing here changes a request.'
		},
		{
			target: '[data-slot="destination-group"][data-accent="levers"]',
			title: 'Levers: change the traffic',
			body: 'Filters rewrite requests on the wire and steering corrects sessions that drift. Dry-run a filter against captured traffic before you turn it on.'
		},
		{
			target: '[data-slot="destination-group"][data-accent="system"]',
			title: 'System, and where to learn more',
			body: 'Memory, settings and help. Every card has Open and, where there is one, How it works. Replay this tour any time from Take a tour.'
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

			<DestinationGroup accent="insight" columns={4} title="Insight">
				<DestinationCard
					group="insight"
					tag="Sessions"
					stat={{
						value: `${formatCount(sessions.length)}${hasMoreSessions ? '+' : ''}`,
						label: 'sessions stored'
					}}
					openHref="/sessions"
					howItWorksHref="/help/guides/inspecting-requests"
				/>
				<DestinationCard group="insight" tag="Analysis" openHref="/analysis" />
				<DestinationCard
					group="insight"
					tag="Prompts"
					openHref="/prompts"
					howItWorksHref="/help/guides/anomalies"
				/>
				<DestinationCard group="insight" tag="Agents" openHref="/agents" />
				<DestinationCard group="insight" tag="Tools" openHref="/tools" />
				<DestinationCard group="insight" tag="Diagnostics" openHref="/diagnostics" />
				<DestinationCard group="insight" tag="Projects" openHref="/projects" />
			</DestinationGroup>

			<DestinationGroup accent="levers" columns={4} title="Levers">
				<DestinationCard
					group="levers"
					tag="Filters"
					openHref="/filter/workbench"
					howItWorksHref="/help/guides/filter-rules"
				/>
				<DestinationCard
					group="levers"
					tag="Steering"
					openHref="/steering"
					howItWorksHref="/help/guides/steering-concepts"
				/>
				<DestinationCard group="levers" tag="Steerer monitor" openHref="/steerers" />
				<DestinationCard group="levers" tag="Fleet" openHref="/fleet" />
			</DestinationGroup>

			<DestinationGroup accent="system" columns={4} title="System">
				<DestinationCard group="system" tag="Memory" openHref="/memory" />
				<DestinationCard
					group="system"
					tag="Skills"
					stat={{ value: skillsWaiting, label: 'skills waiting on you' }}
					openHref="/skills"
				/>
				<DestinationCard group="system" tag="Settings" openHref="/settings" />
				<DestinationCard group="system" tag="Help" openHref="/help" />
			</DestinationGroup>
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
