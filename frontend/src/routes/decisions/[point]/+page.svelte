<script lang="ts">
	import { onMount, tick, untrack } from 'svelte';
	import { page } from '$app/state';
	import { Archive, ArrowLeft, Download } from '@lucide/svelte';
	import {
		decisionsExportHref,
		getDecisionPoint,
		getDecisionPoints,
		getDecisionRecords,
		getDecisionsCalibration,
		getHeldComparisons,
		modeSettingKey,
		takeBackModel,
		type DecisionMode,
		type DecisionsCalibration,
		type HeldComparison,
		type PointDetail,
		type PointsReport,
		type RecordShow,
		type SelectedModel,
		type WindowDays
	} from '$lib/api/decisions';
	import { patchSetting } from '$lib/api/settings';
	import DecisionsOffStrip from '$lib/components/decisions/DecisionsOffStrip.svelte';
	import PointEvidence from '$lib/components/decisions/PointEvidence.svelte';
	import PointLearning from '$lib/components/decisions/PointLearning.svelte';
	import PointOverview from '$lib/components/decisions/PointOverview.svelte';
	import PointQuestions from '$lib/components/decisions/PointQuestions.svelte';
	import PointRecords from '$lib/components/decisions/PointRecords.svelte';
	import StateGlyph from '$lib/components/decisions/StateGlyph.svelte';
	import FilteredEmptyState from '$lib/components/shared/FilteredEmptyState.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import OverviewBand from '$lib/components/shared/OverviewBand.svelte';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import { Button } from '$lib/components/ui/button';
	import { Select } from '$lib/components/ui/select';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import * as Tabs from '$lib/components/ui/tabs';
	import {
		formatCount,
		formatDay,
		formatMs,
		NO_VALUE,
		windowLabel,
		windowOf,
		WINDOWS
	} from '$lib/decisions/format';
	import {
		listHref,
		POINT_TABS,
		pointHref,
		recordHref,
		replaceUrl,
		retiredHref,
		SHOWS,
		type PointTab
	} from '$lib/decisions/links';
	import { failureOf, Loaded, outcomeOf } from '$lib/decisions/loaded.svelte';
	import { RecordPages } from '$lib/decisions/recordPages.svelte';
	import { onDecisionsRefresh } from '$lib/decisions/refresh';
	import { detailLines } from '$lib/decisions/weekly';
	import { stateWord } from '$lib/decisions/words';
	import { invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';
	import { formatRelative } from '$lib/time';

	const name = $derived(page.params.point ?? '');
	const params = $derived(page.url.searchParams);
	const days = $derived(windowOf(params.get('days')));
	const tab = $derived(POINT_TABS.find((t) => t.value === params.get('tab'))?.value ?? 'overview');
	const show = $derived(SHOWS.find((s) => s.value === params.get('show'))?.value ?? 'all');

	function choose(change: { days?: WindowDays; tab?: PointTab; show?: RecordShow }): void {
		replaceUrl(pointHref(name, { days, tab, show, ...change }));
	}

	const detail = new Loaded<PointDetail>();
	const report = new Loaded<PointsReport>();
	const calibration = new Loaded<DecisionsCalibration>();
	const held = new Loaded<HeldComparison[] | null>();
	const records = new RecordPages();
	let now = $state(Date.now());

	/** The links on the page are built from the name in the URL, whatever the answer says. */
	const point = $derived(detail.data === null ? null : { ...detail.data, point: name });
	const label = $derived(point?.label ?? name);
	const layer = $derived(report.data?.layer ?? point?.layer);
	const weekRow = $derived(calibration.data?.points.find((row) => row.point === name));
	const weeks = $derived(calibration.data?.weeks ?? []);
	const lines = $derived(
		weekRow === undefined ? [] : detailLines(weekRow, weeks, calibration.data?.lesson_holds ?? [])
	);

	/** A 404 while the list answers means this name; without the list, this mike lacks the routes. */
	const unknownName = $derived(
		detail.failure?.status === 404 && !detail.failure.retired && report.data !== null
	);

	async function loadPoint(): Promise<void> {
		const [of, over] = [name, days];
		void report.load(() => getDecisionPoints(over));
		if (await detail.load(() => getDecisionPoint(of, over))) now = Date.now();
	}
	/** A mike that does not compare held lessons, or fails to, only leaves the section out. */
	const loadHeld = () => held.load(getHeldComparisons);
	const loadWeeks = () => calibration.load(getDecisionsCalibration);
	const openRecords = () => {
		const [of, over, which] = [name, days, show];
		return records.open((before) => getDecisionRecords(of, { days: over, show: which, before }));
	};

	$effect(() => {
		void name;
		untrack(() => {
			detail.clear();
			records.clear();
			modeError = null;
		});
	});
	$effect(() => {
		void [name, days];
		untrack(() => void loadPoint());
	});
	$effect(() => {
		if (tab === 'overview') untrack(() => void loadWeeks());
	});
	$effect(() => {
		if (tab === 'overview' && name === 'lesson_supply') untrack(() => void loadHeld());
	});
	$effect(() => {
		void [name, days, show];
		if (tab === 'decisions') untrack(() => void openRecords());
	});
	onMount(() =>
		onDecisionsRefresh(() => {
			void loadPoint();
			if (tab === 'overview') void loadWeeks();
			if (tab === 'overview' && name === 'lesson_supply') void loadHeld();
			if (tab === 'decisions') void records.refresh();
		})
	);

	/** The weeks stand low on the page and arrive last, so the link to them is followed once they do. */
	let followed = false;
	$effect(() => {
		if (followed || page.url.hash !== '#weeks' || point === null || lines.length === 0) return;
		followed = true;
		void tick().then(() => document.getElementById('weeks')?.scrollIntoView());
	});

	let saving = $state(false);
	let modeError = $state<string | null>(null);

	async function changeMode(mode: DecisionMode): Promise<void> {
		saving = true;
		modeError = null;
		try {
			await patchSetting(modeSettingKey(name), mode);
			await invalidateApiCache('/api/decisions');
			await loadPoint();
		} catch (err) {
			modeError = failureOf(err).message;
		} finally {
			saving = false;
		}
	}

	/** The page shows the model as chosen until the server has answered and the point is read again. */
	async function takeBack(model: SelectedModel, reason: string): Promise<string | null> {
		const [of, since] = [name, days];
		const refused = await outcomeOf(
			() => takeBackModel(of, model, reason),
			async () => {
				const chosen = (await getDecisionPoint(of, since)).learned?.selected ?? [];
				return !chosen.some((now) => now.kind === model.kind && now.model === model.model);
			},
			{
				failed: 'Could not take the model out of use',
				undone: 'The model is still in use.',
				unsure: 'the model may still be in use. Try again in a moment.'
			}
		);
		if (refused === null) await loadPoint();
		return refused;
	}

	const quietWindow = $derived(point?.volume?.asked === 0);
	const facts = $derived.by(() => {
		const count = (value: number | undefined) =>
			value === undefined || quietWindow ? NO_VALUE : value;
		const time = quietWindow ? undefined : point?.time;
		return [
			{ label: 'Asked', value: point?.volume?.asked ?? NO_VALUE },
			{ label: 'Answered', value: count(point?.volume?.answered) },
			{ label: 'Applied', value: count(point?.volume?.applied) },
			{ label: 'Median time', value: formatMs(time?.p50_ms) },
			{ label: '95% within', value: formatMs(time?.p95_ms) },
			{ label: 'Proven cases', value: point?.labels?.independent?.total ?? NO_VALUE }
		];
	});
	const note = $derived.by(() => {
		if (point === null) return null;
		if (quietWindow && point.last_asked_at)
			return `Last asked ${formatDay(point.last_asked_at, now)}`;
		if (quietWindow && (point.volume?.by_rule ?? 0) > 0)
			return `${formatCount(point.volume.by_rule)} settled by a rule`;
		if (quietWindow && (point.volume?.by_fit ?? 0) > 0)
			return `${formatCount(point.volume.by_fit ?? 0)} by a learned model`;
		if (quietWindow) return 'Never asked';
		return point.last_applied_at
			? `Last applied ${formatRelative(point.last_applied_at, now)}`
			: 'Never applied';
	});
</script>

<svelte:head><title>{label} — Decisions — mike</title></svelte:head>

<section class="point" data-slot="decision-point-page">
	<a class="back" href={listHref(days)}>
		<ArrowLeft size={14} aria-hidden="true" />Decisions
	</a>

	{#if detail.failure?.retired && point === null}
		<FilteredEmptyState
			icon={Archive}
			filtered
			emptyText=""
			filteredText="{name} is retired"
			filteredSubtext="mike no longer asks it."
		>
			<Button variant="outline" href={retiredHref()}>Retired points</Button>
		</FilteredEmptyState>
	{:else if unknownName && point === null}
		<LoadErrorBanner
			title="No decision point is called {name}"
			backHref={listHref(days)}
			backLabel="Decisions"
		/>
	{:else}
		{#if detail.failure !== null}
			{#if detail.failure.retired || unknownName}
				<LoadErrorBanner
					title={unknownName ? `No decision point is called ${name}` : `${name} is retired`}
					backHref={listHref(days)}
					backLabel="Decisions"
				/>
			{:else if detail.failure.status === 404}
				<LoadErrorBanner
					title="This mike has no decisions data"
					detail="The page is newer than the running mike. Deploy the current build, then retry."
					onRetry={() => void loadPoint()}
				/>
			{:else}
				<LoadErrorBanner
					title="Could not load {label}"
					detail={detail.failure.message}
					onRetry={() => void loadPoint()}
				/>
			{/if}
		{/if}
		{#if detail.failure === null || point !== null}
			<PageIntro title={label} level="h1">
				{#if point !== null}
					<span class="why">
						<span class="why__glyph"><StateGlyph state={point.state} silent /></span>
						<strong>{stateWord(point.state)}.</strong>
						{point.why ?? ''}
					</span>
				{:else}
					<span class="sr-only" role="status">Loading decisions</span>
					<Skeleton style="width: 60ch; margin-top: 4px" />
				{/if}
				{#snippet actions()}
					<Select
						class="point__window"
						aria-label="Window"
						value={String(days)}
						options={WINDOWS.map((w) => ({ value: String(w.value), label: w.label }))}
						onchange={(event) => choose({ days: windowOf(event.currentTarget.value) })}
					/>
					<Button variant="outline" href={decisionsExportHref(days, name)} download>
						<Download aria-hidden="true" />Export
					</Button>
				{/snippet}
			</PageIntro>

			<DecisionsOffStrip {layer} />
			<div class="band" data-quiet={layer?.on === false ? '' : undefined}>
				<OverviewBand label="{label} in the last {windowLabel(days)}" {facts}>
					{note ?? ''}
				</OverviewBand>
			</div>

			<Tabs.Root
				bind:value={() => tab, (value) => choose({ tab: value as PointTab, show: 'all' })}
				class="point__tabs"
			>
				<Tabs.List aria-label={label}>
					{#each POINT_TABS as item (item.value)}
						<Tabs.Trigger value={item.value}>{item.label}</Tabs.Trigger>
					{/each}
				</Tabs.List>
				<Tabs.Content value={tab}>
					{#if tab === 'decisions' && records.failure !== null}
						<div class="failure">
							<LoadErrorBanner
								title="Could not load the decisions"
								detail={records.failure.message}
								onRetry={() => void (records.lines === null ? openRecords() : records.refresh())}
							/>
						</div>
					{/if}
					{#if tab !== 'decisions' || records.failure === null || records.lines !== null}
						<div
							class="edge mech-group"
							style:--edge-pad="1px"
							aria-busy={point === null || detail.busy}
						>
							{#if tab === 'decisions'}
								<PointRecords
									lines={records.lines}
									{show}
									{days}
									newer={records.newer}
									hasMore={records.hasMore}
									busy={records.busy}
									loadingMore={records.loadingMore}
									hrefOf={(id) => recordHref(name, id, { days, show })}
									onShow={(value) => choose({ show: value })}
									onNewer={() => records.showNewer()}
									onMore={() => void records.more()}
								/>
							{:else if point === null}
								<div class="waiting">
									{#each { length: 6 }, i (i)}
										<Skeleton style="width: {i % 2 === 0 ? 46 : 34}%" />
									{/each}
								</div>
							{:else if tab === 'overview'}
								<PointOverview
									{point}
									{days}
									{weeks}
									{lines}
									{saving}
									{modeError}
									held={held.data}
									{now}
									onMode={(mode) => void changeMode(mode)}
								/>
							{:else if tab === 'evidence'}
								<PointEvidence {point} {now} />
							{:else if tab === 'learning'}
								<PointLearning {point} {now} onTakeBack={takeBack} />
							{:else}
								<PointQuestions {point} {days} {now} />
							{/if}
						</div>
					{/if}
				</Tabs.Content>
			</Tabs.Root>
		{/if}
	{/if}
</section>

<style>
	.point {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		min-width: 0;
		padding: var(--space-4);
		overflow-wrap: anywhere;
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
	.why {
		color: var(--text-1);
		font-size: var(--text-md);
	}
	.why__glyph {
		display: inline-flex;
		margin-right: var(--space-1);
		vertical-align: -2px;
	}
	.why > strong {
		font-weight: var(--weight-medium);
	}
	.band[data-quiet] :global(dd) {
		color: var(--text-3);
	}
	.failure {
		margin-bottom: var(--space-4);
	}
	.waiting {
		display: flex;
		flex-direction: column;
		gap: var(--space-5);
		padding: var(--space-4);
	}
	.point :global(.point__window) {
		width: 120px;
	}
	.point :global(.point__tabs) {
		gap: var(--space-4);
	}
</style>
