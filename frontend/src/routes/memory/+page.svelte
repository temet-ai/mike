<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { SvelteMap, SvelteSet, SvelteURLSearchParams } from 'svelte/reactivity';
	import { History, HelpCircle } from '@lucide/svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import HelpHint from '$lib/components/shared/HelpHint.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import FilteredEmptyState from '$lib/components/shared/FilteredEmptyState.svelte';
	import FilterScopeStatus from '$lib/components/shared/FilterScopeStatus.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import WhatThisTouches from '$lib/components/memory/WhatThisTouches.svelte';
	import RunsStrip from '$lib/components/memory/RunsStrip.svelte';
	import DecisionActionCard from '$lib/components/memory/DecisionActionCard.svelte';
	import RelationsSection from '$lib/components/memory/RelationsSection.svelte';
	import TopicMergesSection from '$lib/components/memory/TopicMergesSection.svelte';
	import { readTopicMerges } from '$lib/components/memory/readTopicMerges';
	import { topicMergeViewOf, type TopicMergeView } from '$lib/components/memory/topicMergeWords';
	import type { TopicMerge } from '$lib/api/lessonFiling';
	import MemorySection from '$lib/components/memory/MemorySection.svelte';
	import OutcomesSection from '$lib/components/memory/OutcomesSection.svelte';
	import DirectiveProposalsSection from '$lib/components/memory/DirectiveProposalsSection.svelte';
	import PatternCandidatesPanel from '$lib/components/memory/PatternCandidatesPanel.svelte';
	import {
		DECISIONS_PER_PAGE,
		RELATIONS_PER_PAGE,
		readListPage
	} from '$lib/components/memory/listPages';
	import {
		confirmedResult,
		decidedBefore,
		rejectedResult
	} from '$lib/components/memory/relationWords';
	import { ApiError } from '$lib/api';
	import { failureOf } from '$lib/decisions/loaded.svelte';
	import { sendOrFindOut } from '$lib/decisions/sendOrFindOut';
	import {
		getLatestConsolidationRuns,
		getMemoryDecisions,
		restoreLesson,
		describeActionKind,
		type ActionKind,
		type ConsolidationAction,
		type ConsolidationRun
	} from '$lib/api/memoryDecisions';
	import {
		getLessonRelations,
		getLessonOutcomes,
		confirmLessonRelation,
		rejectLessonRelation,
		isDecidableRelation,
		type LessonRelation,
		type RightKind,
		type LessonOutcomeSummary
	} from '$lib/api/memoryFeedback';
	import { getFleetProjects } from '$lib/fleet/api';
	import type { FleetProjectSummary } from '$lib/fleet/types';
	import { projectNames } from '$lib/projectNames.svelte';
	import { invalidateApiCache, onApiCacheUpdate } from '$lib/stores/cache/apiCache.svelte';
	import type { MemoryPageData } from './+page';

	const { data }: { data: MemoryPageData } = $props();

	const ACTION_KINDS: ActionKind[] = [
		'promoted_to_daily',
		'promoted_to_long_term',
		'archived_duplicate',
		'archived_trimmed',
		'archived_expired',
		'deleted_expired',
		'evaluated'
	];

	let runs = $state<ConsolidationRun[]>([]);
	let nextNightlyAt = $state<string | null>(null);
	let runsError = $state<string | null>(null);

	async function retryRuns(): Promise<void> {
		runsError = null;
		try {
			({ runs, nextNightlyAt } = await getLatestConsolidationRuns());
		} catch (err) {
			runsError = err instanceof ApiError ? err.message : String(err);
		}
	}

	// Set in one go, not in onMount: the section stands above the others and must not push them down.
	// svelte-ignore state_referenced_locally
	let topicMerges = $state.raw<TopicMerge[] | null>(data.topicMerges);
	// svelte-ignore state_referenced_locally
	let topicMergesError = $state<string | null>(data.topicMergesLoadError);

	async function retryTopicMerges(): Promise<void> {
		topicMergesError = null;
		try {
			topicMerges = await readTopicMerges();
		} catch (err) {
			topicMergesError = failureOf(err).message;
		}
	}

	function showTopicMerges(view: TopicMergeView): void {
		const search = new SvelteURLSearchParams(page.url.searchParams.toString());
		search.set('topics', view);
		void goto(resolve(`/memory?${search}`), { replace: true, reset: false });
	}

	let relationItems = $state<LessonRelation[]>([]);
	let relationsTotal = $state(0);
	let relationsPage = $state(1);
	let relationsError = $state<string | null>(null);
	let relationsLoading = $state(false);

	async function showRelations(next: number): Promise<void> {
		const read = await readListPage(
			async (slice) => {
				const answer = await getLessonRelations(slice);
				return { items: answer.items, total: answer.total_count };
			},
			next,
			RELATIONS_PER_PAGE
		);
		relationItems = read.items;
		relationsTotal = read.total;
		relationsPage = read.page;
	}

	async function retryRelations(): Promise<void> {
		relationsLoading = true;
		relationsError = null;
		try {
			await showRelations(1);
		} catch (err) {
			relationsError = err instanceof ApiError ? err.message : String(err);
		} finally {
			relationsLoading = false;
		}
	}

	// One card is often answered before the one above it is saved.
	const decidingRelations = new SvelteSet<number>();
	/** What each answer given on this visit did; it stays while the pages are turned. */
	const relationResults = new SvelteMap<number, string>();
	let relationDecideErrors = $state<Record<number, string>>({});
	let relationDecisionAnnouncement = $state('');

	/** The relation as mike has it now, or null while it is undecided. One can only be read in its list. */
	async function findDecided(id: number, onPage: number): Promise<LessonRelation | null> {
		await invalidateApiCache('/api/memory/relations');
		const offset = (onPage - 1) * RELATIONS_PER_PAGE;
		const { items } = await getLessonRelations({ offset, limit: RELATIONS_PER_PAGE });
		const now = items.find((relation) => relation.id === id);
		return now === undefined || isDecidableRelation(now.status) ? null : now;
	}

	async function decideRelation(
		relation: LessonRelation,
		save: () => Promise<LessonRelation>,
		asked: 'confirmed' | 'rejected',
		itsResult: string
	): Promise<void> {
		const { id } = relation;
		const onPage = relationsPage;
		decidingRelations.add(id);
		const nextErrors = { ...relationDecideErrors };
		delete nextErrors[id];
		relationDecideErrors = nextErrors;
		relationDecisionAnnouncement = '';
		try {
			const updated = await sendOrFindOut(save, () => findDecided(id, onPage));
			const result = updated.status === asked ? itsResult : decidedBefore(updated);
			relationItems = relationItems.map((r) => (r.id === id ? updated : r));
			relationResults.set(id, result);
			relationDecisionAnnouncement = result;
		} catch (err) {
			relationDecideErrors = { ...relationDecideErrors, [id]: failureOf(err).message };
		} finally {
			decidingRelations.delete(id);
		}
	}

	function handleConfirmRelation(relation: LessonRelation): void {
		const save = () => confirmLessonRelation(relation.id);
		void decideRelation(relation, save, 'confirmed', confirmedResult(relation));
	}
	function handleRejectRelation(relation: LessonRelation, rightKind?: RightKind): void {
		const save = () => rejectLessonRelation(relation.id, rightKind);
		void decideRelation(relation, save, 'rejected', rejectedResult(relation, rightKind));
	}

	let lessonOutcomes = $state<LessonOutcomeSummary[]>([]);
	let outcomesError = $state<string | null>(null);
	let outcomesLoading = $state(false);

	async function retryOutcomes(): Promise<void> {
		outcomesLoading = true;
		outcomesError = null;
		try {
			lessonOutcomes = await getLessonOutcomes();
		} catch (err) {
			outcomesError = err instanceof ApiError ? err.message : String(err);
		} finally {
			outcomesLoading = false;
		}
	}

	let decisionItems = $state<ConsolidationAction[]>([]);
	let decisionsTotal = $state(0);
	let decisionsPage = $state(1);
	let decisionsError = $state<string | null>(null);
	let decisionLoads = $state(0);
	const decisionsLoading = $derived(decisionLoads > 0);
	let pageRoot = $state<HTMLElement | null>(null);
	/** Pixels kept free under the page, so that a shorter list does not move the filter form down the window. */
	let roomBelow = $state(0);

	let projectFilter = $state('');
	let sessionFilter = $state('');
	let fileFilter = $state('');
	let actionKindFilter = $state<'' | ActionKind>('');

	let projects = $state<FleetProjectSummary[]>([]);
	let projectsError = $state<string | null>(null);
	let projectOtherMode = $state(false);

	async function retryProjects(): Promise<void> {
		projectsError = null;
		try {
			projects = await getFleetProjects();
		} catch (err) {
			projectsError = err instanceof Error ? err.message : String(err);
		}
	}

	const PROJECT_OTHER_VALUE = '__other__';

	const sortedProjects = $derived([...projects].sort(projectNames.compare));
	const projectPathSet = $derived(new Set(projects.map((p) => p.project_path)));

	// When projectFilter is empty, only the explicit "Other" pick decides which control shows —
	// otherwise a typed value stood in the box would vanish the instant it's cleared. Once
	// projectFilter is non-empty, its own membership in the known list is authoritative, so a
	// programmatic assignment (URL param, empty-state suggestion) always displays correctly even
	// if projectOtherMode is stale.
	const projectIsOther = $derived(
		projectFilter === '' ? projectOtherMode : !projectPathSet.has(projectFilter)
	);
	const projectSelectValue = $derived(projectIsOther ? PROJECT_OTHER_VALUE : projectFilter);

	function handleProjectSelectChange(event: Event): void {
		const value = (event.currentTarget as HTMLSelectElement).value;
		if (value === PROJECT_OTHER_VALUE) {
			projectOtherMode = true;
			projectFilter = '';
		} else {
			projectOtherMode = false;
			projectFilter = value;
		}
	}

	function applyKnownProjectFromEmptyState(projectPath: string): void {
		projectOtherMode = false;
		projectFilter = projectPath;
		void loadDecisions();
	}

	interface AppliedDecisionFilters {
		project: string;
		session: string;
		file: string;
		actionKind: '' | ActionKind;
	}
	const EMPTY_APPLIED_FILTERS: AppliedDecisionFilters = {
		project: '',
		session: '',
		file: '',
		actionKind: ''
	};
	let appliedFilters = $state<AppliedDecisionFilters>({ ...EMPTY_APPLIED_FILTERS });

	const hasAppliedFilters = $derived(
		!!(
			appliedFilters.project ||
			appliedFilters.session ||
			appliedFilters.file ||
			appliedFilters.actionKind
		)
	);

	const filtersDirty = $derived(
		projectFilter !== appliedFilters.project ||
			sessionFilter !== appliedFilters.session ||
			fileFilter !== appliedFilters.file ||
			actionKindFilter !== appliedFilters.actionKind
	);

	function describeAppliedFilters(filters: AppliedDecisionFilters): string {
		const parts: string[] = [];
		if (filters.project) parts.push(`project ${projectNames.label(filters.project)}`);
		if (filters.session) parts.push(`session ${filters.session}`);
		if (filters.file) parts.push(`file ${filters.file}`);
		if (filters.actionKind) parts.push(describeActionKind(filters.actionKind).label.toLowerCase());
		return parts.length > 0 ? parts.join(', ') : 'every captured decision';
	}
	const scopeLabel = $derived(describeAppliedFilters(appliedFilters));

	const filteredEmptyText = $derived(`No decisions match ${scopeLabel}`);
	const filteredEmptySubtext = $derived(
		'Project, session, and file filters all require an exact match on the stored value — no partial, alias, or case-insensitive matching. Clear the filters, or pick a known project below.'
	);

	function filtersToQuery(filters: AppliedDecisionFilters) {
		const query: {
			project?: string;
			session?: string;
			file?: string;
			action_kind?: ActionKind;
		} = {};
		if (filters.project) query.project = filters.project;
		if (filters.session) query.session = filters.session;
		if (filters.file) query.file = filters.file;
		if (filters.actionKind) query.action_kind = filters.actionKind;
		return query;
	}

	// Counts the reads, so an answer that a later read overtook does not replace what that one shows.
	let decisionReads = 0;

	/** The list and the scope above it stay as they are until the answer replaces both. */
	async function readDecisions(next: number, filters: AppliedDecisionFilters): Promise<void> {
		const mine = ++decisionReads;
		const query = filtersToQuery(filters);
		const read = await readListPage(
			async (slice) => {
				const answer = await getMemoryDecisions({ ...query, ...slice });
				return { items: answer.items, total: answer.total_count };
			},
			next,
			DECISIONS_PER_PAGE
		);
		if (mine !== decisionReads) return;
		appliedFilters = filters;
		decisionItems = read.items;
		decisionsTotal = read.total;
		decisionsPage = read.page;
	}

	function showDecisions(next: number): Promise<void> {
		return readDecisions(next, appliedFilters);
	}

	async function loadDecisions(): Promise<void> {
		const filters: AppliedDecisionFilters = {
			project: projectFilter,
			session: sessionFilter,
			file: fileFilter,
			actionKind: actionKindFilter
		};
		decisionLoads += 1;
		roomBelow = window.innerHeight;
		try {
			await readDecisions(1, filters);
			decisionsError = null;
		} catch (err) {
			appliedFilters = filters;
			decisionsError = err instanceof ApiError ? err.message : String(err);
		} finally {
			decisionLoads -= 1;
			await tick();
			if (pageRoot) {
				const pageEnd = pageRoot.getBoundingClientRect().bottom - roomBelow;
				roomBelow = Math.max(0, window.innerHeight - pageEnd);
			}
		}
	}

	function applyFilters(event: SubmitEvent): void {
		event.preventDefault();
		void loadDecisions();
	}

	function clearFilters(): void {
		projectFilter = '';
		projectOtherMode = false;
		sessionFilter = '';
		fileFilter = '';
		actionKindFilter = '';
		void loadDecisions();
	}

	let restoringActionId = $state<number | null>(null);
	let restoreErrors = $state<Record<number, string>>({});
	const restoredActionIds = new SvelteSet<number>();
	let restoreAnnouncement = $state('');

	async function handleRestore(action: ConsolidationAction): Promise<void> {
		if (action.lesson_id === null) return;
		restoringActionId = action.id;
		const nextErrors = { ...restoreErrors };
		delete nextErrors[action.id];
		restoreErrors = nextErrors;
		try {
			await restoreLesson(action.lesson_id);
			restoredActionIds.add(action.id);
			restoreAnnouncement = `Lesson #${action.lesson_id} restored.`;
		} catch (err) {
			restoreErrors = {
				...restoreErrors,
				[action.id]: err instanceof ApiError ? err.message : String(err)
			};
			restoreAnnouncement = `Couldn't restore lesson #${action.lesson_id}.`;
		} finally {
			restoringActionId = null;
		}
	}

	onMount(() => {
		runs = data.runs ?? [];
		nextNightlyAt = data.nextNightlyAt;
		runsError = data.runsLoadError;
		decisionItems = data.decisions?.items ?? [];
		decisionsTotal = data.decisions?.total_count ?? 0;
		decisionsError = data.decisionsLoadError;
		relationItems = data.relations?.items ?? [];
		relationsTotal = data.relations?.total_count ?? 0;
		relationsError = data.relationsLoadError;
		lessonOutcomes = data.lessonOutcomes ?? [];
		outcomesError = data.lessonOutcomesLoadError;
		projects = data.projects ?? [];
		projectsError = data.projectsLoadError;

		const urlProject = page.url.searchParams.get('project');
		const urlSession = page.url.searchParams.get('session');
		if (urlProject) projectFilter = urlProject;
		if (urlSession) sessionFilter = urlSession;
		if (urlProject || urlSession) void loadDecisions();

		if (data.relationsLoadError) void retryRelations();
		if (data.lessonOutcomesLoadError) void retryOutcomes();
		if (data.projectsLoadError) void retryProjects();

		// A tab left open overnight loads yesterday's stored answer, whose next nightly time has passed.
		// The fresh one arrives either before the page is drawn or later, as a cache update.
		void retryRuns();
		return onApiCacheUpdate('/api/memory/consolidation/runs', () => void retryRuns(), {
			prefix: true
		});
	});
</script>

<svelte:head>
	<title>Memory — mike</title>
</svelte:head>

<section class="mem-page" bind:this={pageRoot} style:--room-below="{roomBelow}px">
	<header class="mem-page__head">
		<PageIntro title="Memory" level="h1">
			What consolidation has done to your project's
			<span class="mem-lede-term">lessons<HelpHint slug="lesson" /> —</span>
			every promotion, archive, and restore, with the evidence behind it. Answers you give here are carried
			out and kept as feedback.
		</PageIntro>
	</header>

	<WhatThisTouches />

	{#if runsError}
		<LoadErrorBanner
			title="Couldn't load run status"
			detail={runsError}
			hint="The consolidation-runs endpoint may not be reachable yet."
			onRetry={retryRuns}
		/>
	{:else}
		<RunsStrip {runs} {nextNightlyAt} now={Date.now()} />
	{/if}

	<div id="topics" class="mem-topics">
		<TopicMergesSection
			merges={topicMerges}
			failure={topicMergesError}
			onRetry={() => void retryTopicMerges()}
			view={topicMergeViewOf(page.url.searchParams.get('topics'))}
			onView={showTopicMerges}
		/>
	</div>

	{#if relationsError}
		<LoadErrorBanner
			title="Couldn't load lesson relationships"
			detail={relationsError}
			hint="The memory-relations endpoint may not be reachable yet."
			onRetry={retryRelations}
		/>
	{:else if !relationsLoading}
		<RelationsSection
			relations={relationItems}
			total={relationsTotal}
			page={relationsPage}
			onPage={showRelations}
			onConfirm={handleConfirmRelation}
			onReject={handleRejectRelation}
			deciding={decidingRelations}
			results={relationResults}
			decisionAnnouncement={relationDecisionAnnouncement}
			decideErrors={relationDecideErrors}
		/>
	{/if}

	{#if outcomesError}
		<LoadErrorBanner
			title="Couldn't load lesson outcomes"
			detail={outcomesError}
			hint="The lesson-outcomes endpoint may not be reachable yet."
			onRetry={retryOutcomes}
		/>
	{:else if !outcomesLoading}
		<OutcomesSection outcomes={lessonOutcomes} />
	{/if}
	<PatternCandidatesPanel />
	<DirectiveProposalsSection />

	<MemorySection
		title="Decisions"
		total={decisionsError ? 0 : decisionsTotal}
		page={decisionsPage}
		perPage={DECISIONS_PER_PAGE}
		onPage={showDecisions}
	>
		<span class="sr-only" role="status" aria-live="polite">{restoreAnnouncement}</span>
		<form class="mem-filters" onsubmit={applyFilters}>
			<div class="mem-filter mem-filter--project">
				<span class="mem-filter__label">
					<span id="mem-filter-project-label">Project</span>
					<Tooltip
						text="Shows one project's decisions. Pick it from the list, or choose “Other” to type the exact path of a project the list doesn't have yet."
					>
						<HelpCircle size={12} aria-hidden="true" class="mem-filter__label-help" />
					</Tooltip>
				</span>
				<select
					id="mem-filter-project"
					class="mem-filter__select"
					aria-labelledby="mem-filter-project-label"
					value={projectSelectValue}
					onchange={handleProjectSelectChange}
				>
					<option value="">All projects</option>
					{#each sortedProjects as p (p.project_path)}
						<option value={p.project_path}>{projectNames.label(p)}</option>
					{/each}
					<option value={PROJECT_OTHER_VALUE}>Other — type a path</option>
				</select>
				{#if projectSelectValue === PROJECT_OTHER_VALUE}
					<input
						class="mem-filter__input mem-filter__input--other"
						type="text"
						bind:value={projectFilter}
						placeholder="/exact/project/path"
						aria-label="Exact project path"
					/>
				{/if}
				{#if projectsError}
					<span class="mem-filter__error" role="alert">
						Couldn't load the project list: {projectsError}
					</span>
				{/if}
			</div>
			<label class="mem-filter">
				<span class="mem-filter__label">Session</span>
				<input
					class="mem-filter__input"
					type="text"
					bind:value={sessionFilter}
					placeholder="session uuid"
				/>
			</label>
			<label class="mem-filter">
				<span class="mem-filter__label">File</span>
				<input
					class="mem-filter__input"
					type="text"
					bind:value={fileFilter}
					placeholder="path/to/file.rs"
				/>
			</label>
			<label class="mem-filter">
				<span class="mem-filter__label">Action</span>
				<select class="mem-filter__select" bind:value={actionKindFilter}>
					<option value="">All actions</option>
					{#each ACTION_KINDS as kind (kind)}
						<option value={kind}>{describeActionKind(kind).label}</option>
					{/each}
				</select>
			</label>
			<div class="mem-filter__actions">
				<button type="submit" class="mem-filter__apply">Apply</button>
				<button type="button" class="mem-filter__clear" onclick={clearFilters}>Clear</button>
			</div>
			<FilterScopeStatus
				{scopeLabel}
				dirty={filtersDirty || decisionsLoading}
				dirtyMessage={decisionsLoading ? 'Loading…' : undefined}
			/>
		</form>

		{#if decisionsError}
			<LoadErrorBanner
				title="Couldn't load the decision feed"
				detail={decisionsError}
				hint="The memory-decisions endpoint may not be reachable yet."
				onRetry={loadDecisions}
			/>
		{:else if decisionItems.length === 0}
			<FilteredEmptyState
				icon={History}
				filtered={hasAppliedFilters}
				emptyText="No memory decisions recorded yet"
				emptySubtext="Decisions appear here once consolidation runs and promotes, archives, evaluates, or restores a lesson."
				filteredText={filteredEmptyText}
				filteredSubtext={filteredEmptySubtext}
				onClearFilters={clearFilters}
			>
				{#if sortedProjects.length > 0}
					<div class="mem-empty-projects">
						<span class="mem-empty-projects__label">
							Known projects with captured data — pick one to filter by it:
						</span>
						<ul class="mem-empty-projects__list" role="list">
							{#each sortedProjects as p (p.project_path)}
								<li>
									<button
										type="button"
										class="mem-empty-projects__btn"
										onclick={() => applyKnownProjectFromEmptyState(p.project_path)}
									>
										{projectNames.label(p)}
									</button>
								</li>
							{/each}
						</ul>
					</div>
				{:else if projectsError}
					<span class="mem-empty-projects__label">
						Couldn't load the project list to suggest one: {projectsError}
					</span>
				{/if}
			</FilteredEmptyState>
		{:else}
			<ul class="mem-feed" role="list" aria-busy={decisionsLoading}>
				{#each decisionItems as action (action.id)}
					<li>
						<DecisionActionCard
							{action}
							onRestore={handleRestore}
							restoring={restoringActionId === action.id}
							restoreError={restoreErrors[action.id] ?? null}
							restored={restoredActionIds.has(action.id)}
						/>
					</li>
				{/each}
			</ul>
		{/if}
	</MemorySection>
</section>

<style>
	/* Clears the bar at the top when a link leads here. */
	.mem-topics {
		scroll-margin-top: calc(44px + var(--space-4));
	}
	.mem-page {
		padding: 16px 16px calc(16px + var(--room-below));
		display: flex;
		flex-direction: column;
		gap: 16px;
		box-sizing: border-box;
		width: 100%;
		max-width: 1000px;
		margin: 0 auto;
		flex: 1 1 auto;
	}

	/* The dash stays on the line of the word before it. */
	.mem-lede-term {
		white-space: nowrap;
	}
	.mem-lede-term :global(.help-hint-trigger) {
		margin-left: var(--space-1);
		vertical-align: -0.2em;
	}

	.mem-filters {
		display: flex;
		gap: var(--space-3);
		flex-wrap: wrap;
		align-items: flex-end;
	}
	.mem-filter {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		min-width: 160px;
		flex: 1 1 160px;
	}
	/* As wide as its longest name, so the picked project is never cut. */
	.mem-filter--project {
		flex-basis: auto;
		max-width: 100%;
	}
	.mem-filter__label {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		font-size: var(--text-xs);
		color: var(--text-2);
		text-transform: uppercase;
		letter-spacing: var(--track-display);
	}
	:global(.mem-filter__label-help) {
		color: var(--text-3);
		cursor: help;
	}
	.mem-filter__input,
	.mem-filter__select {
		background: var(--surface-2);
		border: var(--hairline) solid var(--line);
		border-radius: var(--r-tol);
		padding: var(--space-1) var(--space-2);
		font-size: var(--text-sm);
		font-family: var(--font-mono, monospace);
		color: var(--text-1);
	}
	.mem-filter__input--other {
		margin-top: var(--space-1);
		width: 100%;
	}
	.mem-filter__error {
		font-size: var(--text-xs);
		color: var(--signal-error);
	}
	.mem-filter__actions {
		display: flex;
		gap: var(--space-2);
	}
	.mem-filter__apply,
	.mem-filter__clear {
		border: var(--hairline) solid var(--line);
		background: var(--surface-2);
		color: var(--text-1);
		border-radius: var(--r-tol);
		padding: var(--space-1) var(--space-3);
		font-size: var(--text-xs);
		cursor: pointer;
		transition:
			border-color var(--dur-1) var(--ease-io),
			color var(--dur-1) var(--ease-io);
	}
	.mem-filter__apply:hover,
	.mem-filter__clear:hover {
		border-color: var(--cyan-border);
		color: var(--text-1);
	}

	.mem-feed {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		margin: 0;
		padding: 0;
		list-style: none;
	}

	.mem-empty-projects {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: var(--space-2);
		width: 100%;
	}
	.mem-empty-projects__label {
		font-size: var(--text-caption);
		color: var(--text-3);
	}
	.mem-empty-projects__list {
		display: flex;
		flex-wrap: wrap;
		justify-content: center;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
		max-width: 64ch;
	}
	.mem-empty-projects__btn {
		border: var(--hairline) solid var(--line);
		background: var(--surface-2);
		color: var(--text-1);
		border-radius: var(--r-tol);
		padding: var(--space-1) var(--space-2);
		font-size: var(--text-xs);
		font-family: var(--font-mono, monospace);
		cursor: pointer;
		overflow-wrap: anywhere;
		transition: border-color var(--dur-1) var(--ease-io);
	}
	.mem-empty-projects__btn:hover {
		border-color: var(--cyan-border);
	}
</style>
