<script lang="ts">
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import { ArrowLeft } from '@lucide/svelte';
	import { NO_ANSWER } from '$lib/api/blindChecks';
	import { getDecisionPoints } from '$lib/api/decisions';
	import CheckFacts from '$lib/components/blind-checks/CheckFacts.svelte';
	import CheckQuestion from '$lib/components/blind-checks/CheckQuestion.svelte';
	import CheckReply from '$lib/components/blind-checks/CheckReply.svelte';
	import CheckState from '$lib/components/blind-checks/CheckState.svelte';
	import { CheckWatch } from '$lib/components/blind-checks/checkWatch.svelte';
	import { checksHref } from '$lib/components/blind-checks/links';
	import { stateTitle } from '$lib/components/blind-checks/words';
	import PartRow from '$lib/components/decisions/PartRow.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { DEFAULT_DAYS, formatInstant } from '$lib/decisions/format';
	import { recordHref } from '$lib/decisions/links';
	import type { LoadFailure } from '$lib/decisions/loaded.svelte';

	const COLUMNS = '480px minmax(0, 1fr)';

	const key = $derived(page.params.key ?? '');
	const watch = new CheckWatch();
	$effect(() => {
		const of = key;
		return untrack(() => watch.follow(of));
	});
	const check = $derived(watch.check);
	const now = $derived(watch.state);

	/** The name of the point, when the check came without it. */
	let foundLabel = $state<{ point: string; label: string } | null>(null);
	$effect(() => {
		if (check === null || check.label !== null) return;
		const { point } = check;
		getDecisionPoints(DEFAULT_DAYS).then(
			({ points }) => {
				const label = points.find((one) => one.point === point)?.label;
				if (label) foundLabel = { point, label };
			},
			() => {
				// The point's id stays in its place.
			}
		);
	});
	const label = $derived(
		check?.label ?? (foundLabel?.point === check?.point ? foundLabel?.label : null) ?? check?.point
	);

	const name = $derived(check === null ? 'Blind check' : `Blind check ${check.number}`);
	const tabTitle = $derived(
		now === null || now.state === 'waiting' ? name : `${stateTitle(now)} — ${name}`
	);
	const back = $derived(
		check === null ? checksHref() : checksHref({ point: check.point, session: check.session.id })
	);
	const decision = $derived(
		check !== null && now?.state === 'stored' && now.record_id !== null
			? recordHref(check.point, now.record_id)
			: null
	);

	function refusalTitle(failure: LoadFailure): string {
		if (failure.status === 403) return "mike did not accept this page's address";
		if (failure.status === 404) return 'No blind check has this address';
		if (failure.status === 503) return 'Blind checks cannot be opened now';
		return 'Could not open the blind check';
	}
	/** Asking again helps where mike was away or in trouble, not where the address is wrong. */
	const canRetry = (failure: LoadFailure) =>
		failure.status === null ||
		failure.status === NO_ANSWER ||
		![403, 404, 410].includes(failure.status);
</script>

<svelte:head><title>{tabTitle} — mike</title></svelte:head>

<section class="check" data-slot="blind-check-page">
	<a class="back" href={back}><ArrowLeft size={14} aria-hidden="true" />Blind checks</a>

	{#if watch.refused !== null}
		<PageIntro title="Blind check" level="h1" />
		{#if watch.routesMissing}
			<LoadErrorBanner
				title="This mike has no blind checks"
				detail="The page is newer than the running mike. Deploy the current build, then retry."
				onRetry={() => watch.retry()}
			/>
		{:else}
			<LoadErrorBanner
				title={refusalTitle(watch.refused)}
				detail={watch.refused.message}
				onRetry={canRetry(watch.refused) ? () => watch.retry() : undefined}
				backHref={checksHref()}
				backLabel="Blind checks"
			/>
		{/if}
	{:else}
		{#if check === null}
			<PageIntro title={name} level="h1">
				<Skeleton style="width: 46ch; margin-block: 4px" />
			</PageIntro>
		{:else}
			<PageIntro
				title={name}
				level="h1"
				description="{label}, decided {formatInstant(check.decided_at)}"
			/>
		{/if}
		<div class="edge mech-group" style:--edge-pad="1px" aria-busy={check === null}>
			<PartRow columns={COLUMNS}>
				{#if check === null}
					{#each { length: 2 }, side (side)}
						<div class="waiting">
							{#if side === 0}<p class="sr-only" role="status">Loading the check</p>{/if}
							{#each { length: 6 }, i (i)}
								<Skeleton style="width: {i % 2 === 0 ? 76 : 54}%" />
							{/each}
						</div>
					{/each}
				{:else}
					<div>
						<div class="side">
							<CheckQuestion instructions={check.instructions} />
							<CheckReply
								number={check.number}
								session={check.session}
								answers={check.answers}
								state={now}
							/>
							<CheckState
								state={now}
								closesAt={check.closes_at}
								failure={watch.unread}
								decisionHref={decision}
								anotherHref={back}
							/>
						</div>
					</div>
					<CheckFacts {check} />
				{/if}
			</PartRow>
		</div>
	{/if}
</section>

<style>
	.check {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		min-width: 0;
		padding: var(--space-4);
	}
	.back {
		display: inline-flex;
		align-items: center;
		align-self: flex-start;
		gap: var(--space-1);
		color: var(--interactive-active-fg);
		font-size: var(--text-sm);
		text-decoration: none;
	}
	.back:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.back:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	/* 60px: the app bar and the page's padding. 188px: where the panel starts, and the same padding
	   below. So the state is in view before the first scroll and at every place after it. */
	.side {
		position: sticky;
		top: 60px;
		display: flex;
		flex-direction: column;
		max-height: calc(100vh - 188px);
	}
	.side > :global(* + *) {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	/* Room is taken from the lines first, down to what still shows two of them, then from the question. */
	.side > :global([data-slot='check-question']) {
		flex: 0 1 auto;
	}
	.side > :global([data-slot='check-reply']) {
		flex: 0 1000 auto;
		min-height: 270px;
	}
	.side > :global([data-slot='check-state']) {
		flex: none;
	}
	.waiting {
		display: flex;
		flex-direction: column;
		gap: var(--space-5);
		padding: var(--space-4);
	}
</style>
