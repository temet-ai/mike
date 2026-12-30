<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import { ChartNoAxesColumn, Download, EyeOff, Search } from '@lucide/svelte';
	import {
		decisionsExportHref,
		getDecisionPoints,
		getDecisionsCalibration,
		getModelRuns,
		getRetiredPoints,
		type DecisionsCalibration,
		type ModelRun,
		type PointsReport,
		type PointState,
		type RetiredPoint,
		type WindowDays
	} from '$lib/api/decisions';
	import { getSettings } from '$lib/api/settings';
	import { checksHref } from '$lib/components/blind-checks/links';
	import DecisionPointsTable from '$lib/components/decisions/DecisionPointsTable.svelte';
	import DecisionsOffStrip from '$lib/components/decisions/DecisionsOffStrip.svelte';
	import DecisionWeeks, { WEEKS_HEADING } from '$lib/components/decisions/DecisionWeeks.svelte';
	import ModelRuns from '$lib/components/decisions/ModelRuns.svelte';
	import RetiredPointsTable from '$lib/components/decisions/RetiredPointsTable.svelte';
	import FilteredEmptyState from '$lib/components/shared/FilteredEmptyState.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import OverviewBand from '$lib/components/shared/OverviewBand.svelte';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import SearchField from '$lib/components/shared/SearchField.svelte';
	import TitleHint from '$lib/components/shared/TitleHint.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import { Button } from '$lib/components/ui/button';
	import { CountFilter } from '$lib/components/ui/count-filter';
	import { Select } from '$lib/components/ui/select';
	import * as Tabs from '$lib/components/ui/tabs';
	import { areaOf } from '$lib/decisions/areas';
	import { DEFAULT_DAYS, windowLabel, windowOf, WINDOWS } from '$lib/decisions/format';
	import { pointHref, replaceUrl, searchOf } from '$lib/decisions/links';
	import {
		arrange,
		hasProvenCase,
		isSortKey,
		listFacts,
		nextSort,
		type Sort
	} from '$lib/decisions/list';
	import { Loaded, type LoadFailure } from '$lib/decisions/loaded.svelte';
	import { onDecisionsRefresh } from '$lib/decisions/refresh';
	import { hasSplitLabels, type WeekLabels } from '$lib/decisions/weekly';
	import { STATES } from '$lib/decisions/words';
	import { DECISIONS_MODEL_KEY } from '$lib/settings/setupModels';
	import { resolvedPathWithSearch } from '$lib/resolveHref';

	type View = 'now' | 'weeks' | 'retired';
	const VIEWS: { value: View; label: string }[] = [
		{ value: 'now', label: 'Now' },
		{ value: 'weeks', label: 'By week' },
		{ value: 'retired', label: 'Retired' }
	];

	const params = $derived(page.url.searchParams);
	const view = $derived(VIEWS.find((v) => v.value === params.get('view'))?.value ?? 'now');
	const days = $derived(windowOf(params.get('days')));
	const chosenState = $derived(STATES.find((s) => s.value === params.get('state'))?.value ?? null);
	const sort = $derived.by<Sort | null>(() => {
		const key = params.get('sort');
		return isSortKey(key) ? { key, dir: params.get('dir') === 'asc' ? 'asc' : 'desc' } : null;
	});
	const urlQuery = $derived(params.get('q') ?? '');
	let query = $derived(urlQuery);

	interface Choice {
		view?: View;
		days?: WindowDays;
		state?: PointState | null;
		q?: string;
		sort?: Sort | null;
	}

	function choose(change: Choice): void {
		const next = { view, days, state: chosenState, q: query, sort, ...change };
		const search = searchOf({
			view: next.view === 'now' ? null : next.view,
			days: next.days === DEFAULT_DAYS ? null : String(next.days),
			state: next.state,
			q: next.q,
			sort: next.sort?.key,
			dir: next.sort?.dir === 'asc' ? 'asc' : null
		});
		replaceUrl(resolvedPathWithSearch(resolve('/decisions'), search));
	}

	const report = new Loaded<PointsReport>();
	const calibration = new Loaded<DecisionsCalibration>();
	const runs = new Loaded<ModelRun[]>();
	/** Only named until a training has put a model in use, so a failed read leaves the name out. */
	const modelName = new Loaded<string | null>();
	const retired = new Loaded<{ points: RetiredPoint[] }>();
	let now = $state(Date.now());

	const points = $derived(report.data?.points ?? null);
	const pointLabels = $derived(new Map((points ?? []).map((p) => [p.point, p.label])));
	const layerOff = $derived(report.data?.layer?.on === false);
	/** The window the figures on screen are of. It differs from `days` until the new ones arrive. */
	let shownDays = $state<WindowDays | null>(null);

	/**
	 * The order is worked out when the reader chooses something and when the first figures of a
	 * window arrive. Reading the figures untracked keeps a refresh from moving a row.
	 */
	const shown = $derived.by(() => {
		void shownDays;
		const choice = { state: chosenState, query, sort };
		return untrack(() => arrange(points ?? [], choice));
	});

	async function loadReport(of: WindowDays): Promise<void> {
		if (!(await report.load(() => getDecisionPoints(of)))) return;
		now = Date.now();
		shownDays = of;
	}
	const loadCalibration = () => calibration.load(getDecisionsCalibration);
	const loadRuns = () => {
		void modelName.load(async () => {
			const { settings } = await getSettings();
			const value = settings.find((s) => s.key === DECISIONS_MODEL_KEY)?.value;
			return typeof value === 'string' ? value : null;
		});
		return runs.load(getModelRuns);
	};
	const loadRetired = () => retired.load(getRetiredPoints);

	function loadView(): void {
		void loadReport(days);
		if (view === 'now') void loadRuns();
		if (view === 'weeks') void loadCalibration();
		if (view === 'retired') void loadRetired();
	}

	/** An old failure of the trainings is forgotten first, or its banner would flash up when the points arrive. */
	function retryAll(): void {
		if (runs.data === null) runs.clear();
		loadView();
	}

	$effect(() => {
		const of = days;
		untrack(() => void loadReport(of));
	});
	$effect(() => {
		if (view === 'now') untrack(() => void loadRuns());
	});
	$effect(() => {
		if (view === 'weeks') untrack(() => void loadCalibration());
		if (view === 'retired') untrack(() => void loadRetired());
	});
	onMount(() => onDecisionsRefresh(loadView));

	/** The points in the order of the other view, whatever order the weeks came in. */
	const weekRows = $derived.by(() => {
		const place = new Map((points ?? []).map((row, at) => [row.point, at]));
		const at = (point: string) => place.get(point) ?? place.size;
		return (calibration.data?.points ?? [])
			.filter((row) => row.label !== null)
			.sort((a, b) => at(a.point) - at(b.point));
	});
	/** The rows wait for that order, so that none moves once it is known. */
	const weeksReady = $derived(
		calibration.data !== null && (points !== null || report.failure !== null)
	);
	const split = $derived(hasSplitLabels(weekRows));
	let labelsBy = $state<'claude' | 'events'>('claude');
	const labels = $derived<WeekLabels>(split ? labelsBy : 'mixed');
	const shownWeekRows = $derived.by(() => {
		const wanted = query.trim().toLowerCase();
		return weekRows.filter((row) =>
			`${row.label} ${row.point} ${areaOf(row.area).label}`.toLowerCase().includes(wanted)
		);
	});
	const noWeeks = $derived(
		calibration.data !== null && !weekRows.some((row) => (row.weekly ?? []).length > 0)
	);
	const WEEKS_HELP: Record<WeekLabels, string> = {
		mixed:
			"The share of answers that a later label agreed with, then the number of labels. Claude wrote most of the labels. Labels by Jev and by mike's own model are left out.",
		claude:
			'The share of answers Claude also gave, then the number it checked. Both can be wrong together.',
		events: 'Later events that point to right or wrong and leave room for doubt.'
	};
	const WEEKS_NAMED =
		'Each column is a week, named by its Monday. The last one is the week so far.';

	const facts = $derived(
		listFacts(points ?? []).map((fact) => (points === null ? { ...fact, value: '—' } : fact))
	);
</script>

<svelte:head><title>Decisions — mike</title></svelte:head>

{#snippet failed(failure: LoadFailure, title: string, retry: () => void)}
	{#if failure.status === 404}
		<LoadErrorBanner
			title="This mike has no decisions data"
			detail="The page is newer than the running mike. Deploy the current build, then retry."
			onRetry={retry}
		/>
	{:else}
		<LoadErrorBanner {title} detail={failure.message} onRetry={retry} />
	{/if}
{/snippet}

<section class="decisions" data-slot="decisions-page">
	<PageIntro
		title="Decisions"
		level="h1"
		description="The small questions mike answers while sessions run: what answers each one, how long it takes, and what shows the answer was right."
	>
		{#snippet actions()}
			{#if view !== 'retired'}
				<Button variant="outline" href={checksHref()}>
					<EyeOff aria-hidden="true" />Blind checks
				</Button>
				<Tooltip
					text="One JSON file with the figures of every point in the last {windowLabel(
						days
					)}. It holds no prompts, facts or reasons."
				>
					{#snippet child({ props })}
						<Button {...props} variant="outline" href={decisionsExportHref(days)} download>
							<Download aria-hidden="true" />Export
						</Button>
					{/snippet}
				</Tooltip>
			{/if}
		{/snippet}
	</PageIntro>

	{#if view !== 'retired'}
		<DecisionsOffStrip layer={report.data?.layer ?? calibration.data?.layer} />
	{/if}
	{#if view === 'now'}
		<div class="band" data-quiet={layerOff ? '' : undefined}>
			{#if points !== null && !hasProvenCase(points) && points.length > 0}
				<OverviewBand label="Decisions in the last {windowLabel(days)}" {facts}>
					No point has a proven case yet. The line under each name says what is missing.
				</OverviewBand>
			{:else}
				<OverviewBand label="Decisions in the last {windowLabel(days)}" {facts} />
			{/if}
		</div>
		<!-- When the points cannot be read either, their own banner says so and its Retry reads both. -->
		{#if runs.failure !== null && report.failure === null}
			<LoadErrorBanner
				title="Could not load the trainings"
				detail={runs.failure.message}
				onRetry={() => void loadRuns()}
			/>
		{/if}
		{#if runs.failure === null || runs.data !== null}
			<ModelRuns runs={runs.data} labels={pointLabels} current={modelName.data} />
		{/if}
	{/if}

	<Tabs.Root
		bind:value={() => view, (value) => choose({ view: value as View })}
		class="decisions__tabs"
	>
		<div class="bar">
			<Tabs.List aria-label="View">
				{#each VIEWS as item (item.value)}
					<Tabs.Trigger value={item.value}>{item.label}</Tabs.Trigger>
				{/each}
			</Tabs.List>
			{#if view !== 'retired'}
				<div class="bar__tools">
					{#if view === 'now'}
						<Select
							class="decisions__window"
							aria-label="Window"
							value={String(days)}
							options={WINDOWS.map((w) => ({ value: String(w.value), label: w.label }))}
							onchange={(event) => choose({ days: windowOf(event.currentTarget.value) })}
						/>
					{/if}
					<SearchField
						class="decisions__filter"
						label="Filter points"
						placeholder="Filter points"
						bind:value={
							() => query,
							(value) => {
								query = value;
								choose({ q: value });
							}
						}
					/>
				</div>
			{/if}
		</div>

		<Tabs.Content value="now">
			{#if view === 'now'}
				<div class="stack">
					{#if report.failure !== null}
						{@render failed(report.failure, 'Could not load the decision points', retryAll)}
					{/if}
					{#if report.failure === null || points !== null}
						{#if points === null}<p class="sr-only" role="status">Loading decisions</p>{/if}
						<DecisionPointsTable
							{points}
							{shown}
							states={report.data?.states}
							state={chosenState}
							{sort}
							{query}
							busy={shownDays !== null && shownDays !== days}
							dimmed={layerOff}
							{now}
							hrefOf={(point) => pointHref(point, { days })}
							onState={(state) => choose({ state })}
							onSort={(key) => {
								if (isSortKey(key)) choose({ sort: nextSort(sort, key) });
							}}
							onAreaOrder={() => choose({ sort: null })}
							onClear={() => {
								query = '';
								choose({ q: '', state: null });
							}}
						/>
					{/if}
				</div>
			{/if}
		</Tabs.Content>

		<Tabs.Content value="weeks">
			{#if view === 'weeks'}
				<div class="stack">
					{#if calibration.failure !== null}
						{@render failed(
							calibration.failure,
							'Could not load the weeks',
							() => void loadCalibration()
						)}
					{/if}
					{#if calibration.failure === null || calibration.data !== null}
						{#if calibration.data === null}
							<p class="sr-only" role="status">Loading decisions</p>
						{/if}
						<div class="edge mech-group" style:--edge-pad="1px">
							<div class="weeks__head">
								<h2 class="machine">{WEEKS_HEADING[labels]}</h2>
								<TitleHint
									text="{WEEKS_HELP[labels]} {WEEKS_NAMED}"
									title={WEEKS_HEADING[labels]}
									size={12}
								/>
								{#if split}
									<span class="weeks__by" aria-hidden="true">Labels by</span>
									<CountFilter
										aria-label="Labels by"
										items={[
											{ value: 'claude', label: 'Claude' },
											{ value: 'events', label: 'Later events' }
										]}
										bind:value={labelsBy}
									/>
								{/if}
							</div>
							{#if noWeeks}
								<FilteredEmptyState
									icon={ChartNoAxesColumn}
									filtered={false}
									emptyText="No week has a labelled answer yet"
									filteredText=""
								/>
							{:else if calibration.data !== null && shownWeekRows.length === 0}
								<FilteredEmptyState
									icon={Search}
									filtered
									emptyText=""
									filteredText="No points match"
									onClearFilters={() => {
										query = '';
										choose({ q: '' });
									}}
								/>
							{:else}
								<DecisionWeeks
									weeks={weeksReady ? (calibration.data?.weeks ?? []) : null}
									points={shownWeekRows}
									{labels}
									dimmed={calibration.data?.layer?.on === false}
									hrefOf={(point) => pointHref(point, { tab: 'overview', hash: 'weeks' })}
								/>
							{/if}
						</div>
					{/if}
				</div>
			{/if}
		</Tabs.Content>

		<Tabs.Content value="retired">
			{#if view === 'retired'}
				<div class="stack">
					{#if retired.failure !== null}
						{@render failed(
							retired.failure,
							'Could not load the retired points',
							() => void loadRetired()
						)}
					{/if}
					{#if retired.failure === null || retired.data !== null}
						{#if retired.data === null}
							<p class="sr-only" role="status">Loading decisions</p>
						{/if}
						<RetiredPointsTable points={retired.data?.points ?? null} />
					{/if}
				</div>
			{/if}
		</Tabs.Content>
	</Tabs.Root>
</section>

<style>
	.decisions {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		padding: var(--space-4);
		min-width: 0;
	}
	.band[data-quiet] :global(dd) {
		color: var(--text-3);
	}
	.bar {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-4);
		min-height: 40px;
	}
	.bar__tools {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.decisions :global(.decisions__tabs) {
		gap: var(--space-4);
	}
	.decisions :global(.decisions__window) {
		width: 120px;
	}
	.decisions :global(.decisions__filter) {
		width: 260px;
	}
	.stack {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.weeks__head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 44px;
		padding: 0 var(--space-3);
	}
	.weeks__head > h2 {
		margin: 0;
		color: var(--text-1);
		font-size: var(--text-xs);
	}
	.weeks__by {
		margin-left: auto;
		color: var(--text-3);
		font-size: var(--text-xs);
	}
</style>
