<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { ArrowLeft } from '@lucide/svelte';
	import {
		drawBlindCheck,
		getBlindPoints,
		getBlindSessions,
		getOpenBlindChecks,
		type BlindPoint,
		type BlindSession,
		type OpenBlindCheck
	} from '$lib/api/blindChecks';
	import { getDecisionPoints } from '$lib/api/decisions';
	import CheckDraw, { type PointChoice } from '$lib/components/blind-checks/CheckDraw.svelte';
	import { checkHref, checksHref, type CheckChoice } from '$lib/components/blind-checks/links';
	import OpenChecks from '$lib/components/blind-checks/OpenChecks.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import { DEFAULT_DAYS } from '$lib/decisions/format';
	import { listHref, replaceUrl } from '$lib/decisions/links';
	import { Loaded, outcomeOf } from '$lib/decisions/loaded.svelte';

	const sessions = new Loaded<BlindSession[]>();
	const named = new Loaded<{ point: string; label: string }[]>();
	const offered = new Loaded<BlindPoint[]>();
	const open = new Loaded<OpenBlindCheck[]>();

	const loadSessions = () => void sessions.load(getBlindSessions);
	const loadOpen = () => void open.load(getOpenBlindChecks);
	/** Of the points only their names are kept: their figures say how mike answered. */
	const namesOfPoints = async () =>
		(await getDecisionPoints(DEFAULT_DAYS)).points.map(({ point, label }) => ({
			point,
			label: label ?? point
		}));
	const loadPoints = () => {
		void named.load(namesOfPoints);
		void offered.load(getBlindPoints);
	};
	onMount(() => {
		loadSessions();
		loadPoints();
		loadOpen();
	});

	const labelOf = (point: string): string =>
		offered.data?.find((one) => one.point === point)?.label ??
		named.data?.find((one) => one.point === point)?.label ??
		point;

	/** The points a check can be drawn for, in the order of the Decisions page. Without that list, all points. */
	const points = $derived.by((): PointChoice[] | null => {
		if ([named, offered].some((list) => list.data === null && list.failure === null)) return null;
		const known = named.data ?? [];
		const counts = offered.data ?? [];
		const ids = known.map((one) => one.point);
		const order =
			counts.length === 0
				? ids
				: [
						...ids.filter((id) => counts.some((one) => one.point === id)),
						...counts.map((one) => one.point).filter((id) => !ids.includes(id))
					];
		return order.map((point) => ({
			point,
			label: labelOf(point),
			answered: counts.find((one) => one.point === point)?.answered ?? 0
		}));
	});
	const pointsFailure = $derived(points?.length === 0 ? (named.failure?.message ?? null) : null);

	const params = $derived(page.url.searchParams);
	let wantedSession = $derived(params.get('session') ?? '');
	let wantedPoint = $derived(params.get('point') ?? '');
	/** Only a session on the list counts. The only one there is needs no choosing. */
	const session = $derived.by(() => {
		const list = sessions.data ?? [];
		if (list.some((one) => one.id === wantedSession)) return wantedSession;
		return list.length === 1 ? (list[0]?.id ?? '') : '';
	});
	const point = $derived(points?.some((one) => one.point === wantedPoint) ? wantedPoint : '');

	let busy = $state(false);
	let refusal = $state<string | null>(null);

	function choose(choice: CheckChoice): void {
		// What the URL asks for stays in it until its list is there to check it against.
		wantedSession = choice.session || (sessions.data === null ? wantedSession : '');
		wantedPoint = choice.point || (points === null ? wantedPoint : '');
		refusal = null;
		replaceUrl(checksHref({ point: wantedPoint, session: wantedSession }));
	}

	async function draw(): Promise<void> {
		// A drawn decision is never drawn again, so a double click must not draw two.
		if (busy || session === '' || point === '') return;
		busy = true;
		refusal = null;
		const wanted = { point, session };
		const before = open.data?.map((check) => check.key);
		let key = '';
		const failed = await outcomeOf(
			async () => {
				key = await drawBlindCheck(wanted.point, wanted.session);
			},
			async () => {
				if (!(await open.load(getOpenBlindChecks)) || before === undefined)
					throw new Error('The open checks cannot be compared.');
				const drawn = open.data?.find(
					(check) =>
						check.point === wanted.point &&
						check.session.id === wanted.session &&
						!before.includes(check.key)
				);
				key = drawn?.key ?? '';
				return drawn !== undefined;
			},
			{
				failed: 'No check was drawn',
				undone: 'No check was drawn.',
				unsure: 'a check may have been drawn. Look under Open checks before you draw another.'
			}
		);
		refusal = failed;
		if (failed === null) await goto(checkHref(key));
		busy = false;
	}

	const routesMissing = $derived(sessions.failure?.status === 404);
	const retryAll = () => {
		loadSessions();
		loadPoints();
		loadOpen();
	};
</script>

<svelte:head><title>Blind checks — Decisions — mike</title></svelte:head>

<section class="checks" data-slot="blind-checks-page">
	<a class="back" href={listHref()}><ArrowLeft size={14} aria-hidden="true" />Decisions</a>

	<PageIntro
		title="Blind checks"
		level="h1"
		description="Answer one of mike's past decisions without seeing what mike answered. mike learns from the answers you give this way."
	/>

	{#if routesMissing}
		<LoadErrorBanner
			title="This mike has no blind checks"
			detail="The page is newer than the running mike. Deploy the current build, then retry."
			onRetry={retryAll}
		/>
	{:else}
		<div class="edge mech-group" style:--edge-pad="1px">
			<CheckDraw
				sessions={sessions.data}
				{points}
				sessionsFailure={sessions.failure?.message}
				{pointsFailure}
				looking={sessions.busy}
				{session}
				{point}
				{busy}
				{refusal}
				onChoose={choose}
				onDraw={() => void draw()}
				onSessions={loadSessions}
				onPoints={loadPoints}
			/>
		</div>
		{#if open.failure !== null}
			<LoadErrorBanner
				title="Could not load the open checks"
				detail={open.failure.message}
				onRetry={loadOpen}
			/>
		{/if}
		<!-- A list that was read stays when a later read fails. It waits for the sessions, which stand above it. -->
		{#if open.data !== null && open.data.length > 0 && (sessions.data !== null || sessions.failure !== null)}
			<div class="edge mech-group" style:--edge-pad="1px">
				<OpenChecks checks={open.data} {labelOf} />
			</div>
		{/if}
	{/if}
</section>

<style>
	.checks {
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
</style>
