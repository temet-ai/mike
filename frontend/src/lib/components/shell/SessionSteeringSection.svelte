<script lang="ts">
	import { untrack } from 'svelte';
	import { page } from '$app/state';
	import { resolve } from '$app/paths';
	import {
		getSessionSteeringPage,
		listSteerers,
		enrolSession,
		disenrolSession,
		getSteeringVocabulary,
		getSessionEvaluations
	} from '$lib/api/steering';
	import type {
		SessionSteeringRow,
		SessionEvaluationRow,
		SteeringVocabulary
	} from '$lib/api/steering';
	import { mergeTimeline } from '$lib/steeringTimeline';
	import { ApiError } from '$lib/api';
	import type { SteererDto, EnrolSessionBody } from '$lib/types';
	import { AUTHORITY_LABELS, STEERING_MODE_LABELS } from '$lib/steering';
	import type { Authority, SteeringMode } from '$lib/steering';
	import { proxyEvents } from '$lib/ws.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import InterventionRow from './InterventionRow.svelte';
	import { UserPlus, UserMinus } from '@lucide/svelte';
	import { Select } from '$lib/components/ui/select';
	import { Button } from '$lib/components/ui/button';
	import { commonSteererFacts, type SteererListRow } from './steererList';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';

	interface Props {
		sessionId: string;
		now: number;
		embedded?: boolean;
		/** The session's steerers, one row each; the parent builds them from enrolments and evaluations. */
		steerers: SteererListRow[];
		/** Called after an enrolment or disenrolment so the parent reloads its list. */
		onChanged?: () => void;
	}

	let { sessionId, now: _now, embedded = false, steerers, onChanged }: Props = $props();

	let rows = $state<SessionSteeringRow[]>([]);
	let totalCount = $state(0);
	let loadingMore = $state(false);
	let loadMoreError = $state<string | null>(null);
	let loading = $state(false);
	let error = $state<string | null>(null);
	let loaded = $state(false);
	let activityExpanded = $state(false);
	let reloadKey = $state(0);
	let ivLoadedForKey = -1;
	let evaluations = $state<SessionEvaluationRow[]>([]);
	let evaluationsNext = $state<number | null>(null);
	let evaluationsOk = $state(false);
	let evaluationsError = $state<string | null>(null);
	let evaluationCount = $state(0);
	let evaluationCountLoaded = $state(false);

	let vocabulary = $state<SteeringVocabulary | null>(null);
	$effect(() => {
		getSteeringVocabulary()
			.then((v) => {
				vocabulary = v;
			})
			.catch(() => {});
	});

	const AUTHORITY_OPTIONS = (['supply_context', 'redirect', 'command'] as const).map((a) => ({
		value: a,
		label: AUTHORITY_LABELS[a]
	}));
	const MODE_OPTIONS = (['augment', 'drive'] as const).map((m) => ({
		value: m,
		label: STEERING_MODE_LABELS[m]
	}));

	const common = $derived(
		commonSteererFacts(
			steerers,
			(m) => STEERING_MODE_LABELS[m as SteeringMode] ?? m,
			(a) => AUTHORITY_LABELS[a as Authority] ?? a
		)
	);

	let enrolPanelOpen = $state(false);
	let availableSteerers = $state<SteererDto[]>([]);
	let steerersLoading = $state(false);
	let steerersError = $state<string | null>(null);
	let selectedSteererValue = $state('');
	const selectedSteererId = $derived(
		selectedSteererValue === '' ? null : Number(selectedSteererValue)
	);
	let enrolAuthority = $state<string>('supply_context');
	let enrolMode = $state<string>('augment');
	let enrolling = $state(false);
	let enrolError = $state<string | null>(null);
	let disenrollingId = $state<number | null>(null);
	let disenrolError = $state<string | null>(null);

	async function openEnrolPanel(): Promise<void> {
		enrolPanelOpen = !enrolPanelOpen;
		if (!enrolPanelOpen) return;
		if (availableSteerers.length > 0) return;
		steerersLoading = true;
		steerersError = null;
		try {
			const all = await listSteerers();
			availableSteerers = all.filter((s) => s.enabled);
			if (availableSteerers.length > 0 && selectedSteererValue === '') {
				selectedSteererValue = String(availableSteerers[0]!.id);
			}
		} catch (err) {
			steerersError = err instanceof ApiError ? err.message : String(err);
		} finally {
			steerersLoading = false;
		}
	}

	async function handleEnrol(): Promise<void> {
		if (enrolling || selectedSteererId === null) return;
		enrolling = true;
		enrolError = null;
		const body: EnrolSessionBody = {
			steerer_id: selectedSteererId,
			authority: enrolAuthority as Authority,
			mode: enrolMode as SteeringMode,
			enrolled_by: 'ui'
		};
		try {
			await enrolSession(sessionId, body);
			enrolPanelOpen = false;
			reloadKey += 1;
			onChanged?.();
		} catch (err) {
			enrolError = err instanceof ApiError ? err.message : String(err);
		} finally {
			enrolling = false;
		}
	}

	async function handleDisenrol(enrolmentId: number): Promise<void> {
		if (disenrollingId !== null) return;
		disenrollingId = enrolmentId;
		disenrolError = null;
		try {
			await disenrolSession(sessionId, enrolmentId);
			reloadKey += 1;
			onChanged?.();
		} catch (err) {
			disenrolError = err instanceof ApiError ? err.message : String(err);
		} finally {
			disenrollingId = null;
		}
	}

	function retry(): void {
		reloadKey += 1;
	}

	let prevSid = '';
	$effect(() => {
		const sid = sessionId;
		untrack(() => {
			if (sid === prevSid) return;
			prevSid = sid;
			rows = [];
			totalCount = 0;
			loadingMore = false;
			loadMoreError = null;
			loaded = false;
			error = null;
			activityExpanded = false;
			ivLoadedForKey = -1;
			evaluations = [];
			evaluationsNext = null;
			evaluationsOk = false;
			evaluationsError = null;
			evaluationCount = 0;
			evaluationCountLoaded = false;
		});
	});

	$effect(() => {
		const sid = sessionId;
		void reloadKey;
		untrack(() => {
			if (!sid) return;
			getSessionEvaluations(sid, { limit: 1 })
				.then((envelope) => {
					if (sessionId !== sid) return;
					evaluationCount = envelope.total_count;
					evaluationCountLoaded = true;
				})
				.catch(() => {
					if (sessionId !== sid) return;
					evaluationCount = 0;
					evaluationCountLoaded = true;
				});
		});
	});

	const STEERING_PAGE_SIZE = 500;
	const EVALUATION_PAGE_SIZE = 200;

	$effect(() => {
		const sid = sessionId;
		const expanded = activityExpanded;
		const key = reloadKey;
		untrack(() => {
			if (!sid || !expanded) return;
			if (ivLoadedForKey === key && loaded) return;
			ivLoadedForKey = key;
			loading = true;
			error = null;
			loadMoreError = null;
			getSessionEvaluations(sid, { limit: EVALUATION_PAGE_SIZE })
				.then((envelope) => {
					if (sessionId !== sid) return;
					evaluations = envelope.evaluations;
					evaluationsNext = envelope.next_before_id;
					evaluationsOk = true;
					evaluationsError = null;
				})
				.catch((err) => {
					if (sessionId !== sid) return;
					evaluations = [];
					evaluationsNext = null;
					evaluationsOk = false;
					evaluationsError = err instanceof ApiError ? err.message : String(err);
				});
			getSessionSteeringPage(sid, { limit: STEERING_PAGE_SIZE })
				.then((envelope) => {
					if (sessionId !== sid) return;
					rows = envelope.rows;
					totalCount = envelope.total_count;
					loaded = true;
				})
				.catch((err) => {
					if (sessionId !== sid) return;
					error = err instanceof ApiError ? err.message : String(err);
					rows = [];
					totalCount = 0;
					loaded = true;
				})
				.finally(() => {
					if (sessionId !== sid) return;
					loading = false;
				});
		});
	});

	async function loadMoreInterventions(): Promise<void> {
		const sid = sessionId;
		if (!sid || loadingMore) return;
		loadingMore = true;
		loadMoreError = null;
		try {
			if (remaining > 0) {
				const envelope = await getSessionSteeringPage(sid, {
					offset: rows.length,
					limit: STEERING_PAGE_SIZE
				});
				if (sessionId !== sid) return;
				rows = [...rows, ...envelope.rows];
				totalCount = envelope.total_count;
			}
			if (evaluationsNext !== null) {
				const page = await getSessionEvaluations(sid, {
					limit: EVALUATION_PAGE_SIZE,
					before_id: evaluationsNext
				});
				if (sessionId !== sid) return;
				evaluations = [...evaluations, ...page.evaluations];
				evaluationsNext = page.next_before_id;
			}
		} catch (err) {
			if (sessionId !== sid) return;
			loadMoreError = err instanceof ApiError ? err.message : String(err);
		} finally {
			if (sessionId === sid) loadingMore = false;
		}
	}

	let refetchTimer: ReturnType<typeof setTimeout> | null = null;
	let processedEvents = 0;

	$effect(() => {
		const total = proxyEvents.totalEvents;
		untrack(() => {
			if (total === processedEvents) return;
			const start = Math.max(processedEvents, total - 200);
			for (let i = start; i < total; i++) {
				const ev = proxyEvents.at(i);
				if (!ev) continue;
				if (
					ev.type === 'RowChanged' &&
					ev.table === 'interventions' &&
					(ev.session_id === null || ev.session_id === sessionId)
				) {
					if (refetchTimer) clearTimeout(refetchTimer);
					refetchTimer = setTimeout(() => {
						refetchTimer = null;
						reloadKey += 1;
					}, 800);
					break;
				}
			}
			processedEvents = total;
		});
	});

	const timeline = $derived(mergeTimeline(rows, evaluations, sessionId));
	const firedCount = $derived(timeline.filter((e) => e.row.verdict === 'fired').length);
	const otherCount = $derived(timeline.length - firedCount);
	const remaining = $derived(Math.max(0, totalCount - rows.length));
	const moreToLoad = $derived(remaining > 0 || evaluationsNext !== null);

	const countLabel = $derived.by(() => {
		if (timeline.length === 0) return '0 interventions';
		const parts: string[] = [];
		if (firedCount > 0) parts.push(`${firedCount} fired`);
		if (otherCount > 0) parts.push(`${otherCount} other evaluation${otherCount === 1 ? '' : 's'}`);
		let label = parts.join(' · ');
		if (remaining > 0) label += ` (${remaining} more not loaded)`;
		return label;
	});

	const suppress = $derived(
		steerers.length === 0 && evaluationCountLoaded && evaluationCount === 0
	);

	const sessionBasePath = $derived(
		`/sessions/${encodeURIComponent(page.params.sessionId ?? sessionId)}`
	);
</script>

{#snippet cancelEnrol()}
	<Button
		size="sm"
		variant="ghost"
		onclick={() => {
			enrolPanelOpen = false;
		}}
	>
		Cancel
	</Button>
{/snippet}

{#if !suppress}
	<section
		class="sss-section"
		class:sss-section--embedded={embedded}
		aria-label="Steering activity"
	>
		<div class="sss-header">
			<span class="sss-title panel-subhd">Steerers</span>
			{#if common.text}
				<span class="sss-common">{common.text}</span>
			{/if}
			{#if !enrolPanelOpen}
				<button
					type="button"
					class="sss-enrol-btn"
					onclick={openEnrolPanel}
					aria-expanded={enrolPanelOpen}
					aria-label="Enrol session in a steerer"
				>
					<UserPlus size={11} aria-hidden="true" />
					Enrol
				</button>
			{/if}
		</div>

		<ul class="sss-steerers" role="list">
			{#each steerers as steerer (steerer.key)}
				{@const own = common.own(steerer)}
				<li class="sss-steerer">
					<span class="sss-steerer-name entity-name">{steerer.name}</span>
					{#if own.tags}
						<span class="sss-steerer-tags">{own.tags}</span>
					{/if}
					{#if own.tally}
						<span class="sss-steerer-tally">{own.tally}</span>
					{/if}
					{#if steerer.enrolmentId !== null}
						{@const enrolmentId = steerer.enrolmentId}
						<button
							type="button"
							class="sss-disenrol-btn"
							disabled={disenrollingId === enrolmentId}
							onclick={() => handleDisenrol(enrolmentId)}
							aria-label="Disenrol from {steerer.name}"
						>
							<UserMinus size={10} aria-hidden="true" />
							{disenrollingId === enrolmentId ? '…' : 'Disenrol'}
						</button>
					{/if}
				</li>
			{/each}
		</ul>
		{#if disenrolError}
			<p class="sss-inline-error" role="alert">{disenrolError}</p>
		{/if}

		{#if enrolPanelOpen}
			<div
				class="sss-enrol-panel"
				data-augmented-ui="tl-clip br-clip border"
				role="region"
				aria-label="Enrol in steerer"
			>
				{#if steerersLoading}
					<p class="sss-panel-loading">Loading steerers…</p>
					{@render cancelEnrol()}
				{:else if steerersError}
					<p class="sss-panel-error" role="alert">{steerersError}</p>
					{@render cancelEnrol()}
				{:else if availableSteerers.length === 0}
					<p class="sss-panel-empty">
						No enabled steerers available.
						<a
							href={resolve(
								`steering/new?mode=guided&session=${sessionId}` as `steering/new?${string}`
							)}
							class="sss-panel-link"
						>
							Create one for this session
						</a>
					</p>
					{@render cancelEnrol()}
				{:else}
					<div class="sss-panel-fields">
						<Select
							class="sss-panel-field"
							label="Steerer"
							bind:value={selectedSteererValue}
							options={availableSteerers.map((x) => ({
								value: String(x.id),
								label: x.display_name
							}))}
						/>
						<Select
							class="sss-panel-field"
							label="Authority"
							bind:value={enrolAuthority}
							options={AUTHORITY_OPTIONS}
						/>
						<Select
							class="sss-panel-field"
							label="Mode"
							bind:value={enrolMode}
							options={MODE_OPTIONS}
						/>
						<div class="sss-panel-actions">
							<Button
								size="sm"
								disabled={enrolling || selectedSteererId === null}
								onclick={handleEnrol}
							>
								{enrolling ? 'Enrolling…' : 'Enrol session'}
							</Button>
							<Button
								size="sm"
								variant="ghost"
								onclick={() => {
									enrolPanelOpen = false;
								}}
							>
								Cancel
							</Button>
						</div>
						<a
							href={resolve(
								`steering/new?mode=guided&session=${sessionId}` as `steering/new?${string}`
							)}
							class="sss-panel-new-steerer"
						>
							New steerer for this session
						</a>
					</div>
					{#if enrolError}
						<p class="sss-inline-error" role="alert">{enrolError}</p>
					{/if}
				{/if}
			</div>
		{/if}

		{#if loading && !loaded}
			<div class="sss-skeleton" aria-hidden="true">
				<div class="sss-skel-row"></div>
				<div class="sss-skel-row sss-skel-row--short"></div>
				<div class="sss-skel-row"></div>
			</div>
		{/if}

		<button
			type="button"
			class="sss-activity-toggle"
			aria-expanded={activityExpanded}
			onclick={() => (activityExpanded = !activityExpanded)}
		>
			<DisclosureMarker open={activityExpanded} size={12} />
			<span class="sss-activity-label panel-subhd">Intervention timeline</span>
			{#if activityExpanded && loaded && rows.length > 0}
				<span class="sss-activity-hint">{countLabel}</span>
			{/if}
		</button>

		{#if activityExpanded}
			{#if loading}
				<p class="sss-loading" role="status">Loading interventions…</p>
			{:else if error}
				<div class="sss-error-wrap">
					<LoadErrorBanner
						title="Couldn't load steering data"
						detail={error}
						hint="The steering endpoint may not be live yet, or this session has no steering rows."
						onRetry={retry}
					/>
				</div>
			{:else if timeline.length === 0 && evaluationsError === null}
				<p class="sss-empty">No interventions recorded for this session yet.</p>
			{:else}
				{#if evaluationsError !== null}
					<p class="sss-inline-error" role="alert">
						Pre-check answers could not be loaded: {evaluationsError}
						<button type="button" class="sss-retry-inline" onclick={retry}>Retry</button>
					</p>
				{/if}
				<div class="sss-list" role="list">
					{#each timeline as entry (entry.key)}
						<div role="listitem">
							<InterventionRow
								row={entry.row}
								{sessionBasePath}
								{vocabulary}
								evaluation={entry.evaluation}
								held={entry.held}
								evaluationsLoaded={evaluationsOk}
							/>
						</div>
					{/each}
				</div>
				{#if moreToLoad}
					<span class="sss-show-all-btn-backing">
						<button
							type="button"
							class="sss-show-all-btn"
							data-augmented-ui="tr-clip bl-clip border"
							disabled={loadingMore}
							onclick={loadMoreInterventions}
						>
							{loadingMore
								? 'Loading...'
								: remaining > 0
									? `Load more interventions (${rows.length} of ${totalCount} loaded)`
									: 'Load earlier evaluations'}
						</button>
					</span>
					{#if loadMoreError}
						<p class="sss-inline-error" role="alert">{loadMoreError}</p>
					{/if}
				{/if}
			{/if}
		{/if}
	</section>
{/if}

<style>
	.sss-section {
		display: flex;
		flex-direction: column;
		gap: 8px;
		padding: 0;
	}

	.sss-section--embedded {
		padding: 0;
	}

	.sss-enrol-btn {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		margin-left: auto;
		padding: 2px 6px;
		border: var(--hairline, 1px) solid var(--border-subtle);
		background: transparent;
		font-family: var(--font-mono, monospace);
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-2);
		cursor: pointer;
	}
	.sss-enrol-btn:hover {
		color: var(--text-strong);
		border-color: var(--border-default);
	}
	.sss-enrol-btn:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}

	.sss-steerers {
		display: flex;
		flex-direction: column;
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.sss-steerer {
		display: grid;
		grid-template-columns: 12rem max-content 1fr auto;
		align-items: center;
		column-gap: var(--space-3, 12px);
		padding: 5px 0;
		border-top: var(--hairline, 1px) solid var(--border-subtle);
	}
	.sss-steerer:first-child {
		border-top: none;
	}
	.sss-steerer-name {
		color: var(--text-strong);
	}
	.sss-steerer-tags,
	.sss-steerer-tally {
		font-family: var(--font-mono, monospace);
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-3);
	}
	.sss-steerer-tally {
		grid-column: 4;
		grid-row: 1;
		text-align: right;
		font-variant-numeric: tabular-nums;
	}
	.sss-disenrol-btn {
		grid-column: 3;
		grid-row: 1;
		justify-self: start;
		display: inline-flex;
		align-items: center;
		gap: 3px;
		padding: 1px 5px;
		border: var(--hairline, 1px) solid var(--border-subtle);
		background: transparent;
		font-family: var(--font-mono, monospace);
		font-size: max(10px, var(--text-floor, 0px));
		color: var(--text-2);
		cursor: pointer;
		opacity: 0;
	}
	.sss-steerer:hover .sss-disenrol-btn,
	.sss-steerer:focus-within .sss-disenrol-btn {
		opacity: 1;
	}
	.sss-disenrol-btn:hover {
		color: var(--status-danger-fg);
		border-color: var(--status-danger-border);
	}
	.sss-disenrol-btn:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 1px;
	}
	.sss-disenrol-btn:disabled {
		opacity: 0.5;
		cursor: not-allowed;
	}

	.sss-header {
		display: flex;
		align-items: center;
		gap: 8px;
		flex-wrap: wrap;
	}

	.sss-skeleton {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}

	.sss-skel-row {
		height: 44px;
		border-radius: 2px;
		background: linear-gradient(
			90deg,
			var(--surface-2) 0%,
			var(--surface-shine) 50%,
			var(--surface-2) 100%
		);
		background-size: 200% 100%;
	}

	.sss-skel-row--short {
		height: 32px;
		opacity: 0.7;
	}

	.sss-skel-row {
		animation: sss-shimmer 1.6s ease-in-out infinite;
	}

	@keyframes sss-shimmer {
		0% {
			background-position: 200% 0;
		}
		100% {
			background-position: -200% 0;
		}
	}

	.sss-error-wrap {
		min-height: 0;
	}

	.sss-empty {
		margin: 0;
		font-family: var(--font-mono, monospace);
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-3);
		padding: 8px 0;
	}

	.sss-list {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}

	.sss-retry-inline {
		margin-left: var(--space-2);
		padding: 0;
		border: 0;
		background: transparent;
		color: inherit;
		font: inherit;
		text-decoration: underline;
		cursor: pointer;
	}

	.sss-show-all-btn-backing {
		align-self: flex-start;
		margin-top: 4px;
		display: inline-flex;
		background: var(--surface-card);
	}
	.sss-show-all-btn {
		--edge: 5px;
		--aug-tr: var(--edge);
		--aug-bl: var(--edge);
		--aug-border-all: 1px;
		--aug-border-bg: var(--border-subtle);
		padding: calc(var(--edge) + 2px) calc(var(--edge) + 5px);
		background: var(--surface-2);
		font-family: var(--font-mono, monospace);
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-2);
		cursor: pointer;
		transition: color var(--dur-1) var(--ease-snap);
	}

	.sss-show-all-btn:hover {
		color: var(--text-strong);
		--aug-border-bg: var(--border-default);
	}

	.sss-show-all-btn:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}

	.sss-activity-toggle {
		display: flex;
		align-items: center;
		gap: 6px;
		width: 100%;
		padding: 5px 8px;
		border: none;
		background: transparent;
		text-align: left;
		cursor: pointer;
		font: inherit;
		color: var(--text-2);
	}

	.sss-activity-toggle:hover {
		background: var(--interactive-hover-surface);
		color: var(--text-strong);
	}

	.sss-activity-toggle:focus-visible {
		outline: none;
		box-shadow: inset 0 0 0 2px var(--interactive-focus-ring);
	}

	.sss-activity-hint {
		font-size: max(10px, var(--text-floor, 0px));
		color: var(--text-faint);
		font-variant-numeric: tabular-nums;
	}

	.sss-loading {
		margin: 0;
		padding: 8px 12px;
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-faint);
	}

	.sss-enrol-panel {
		--edge: 8px;
		--aug-tl: var(--edge);
		--aug-br: var(--edge);
		--aug-border-all: 1px;
		--aug-border-bg: var(--border-default);
		display: flex;
		flex-direction: column;
		gap: 10px;
		padding: calc(var(--edge) + 4px);
		background: var(--surface-2);
	}

	.sss-panel-loading,
	.sss-panel-empty {
		margin: 0;
		font-family: var(--font-mono, monospace);
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-3);
	}

	.sss-panel-error {
		margin: 0;
		font-family: var(--font-mono, monospace);
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--status-danger-fg);
	}

	.sss-panel-link {
		color: var(--status-steering-fg);
		text-decoration: underline;
		text-underline-offset: 2px;
	}

	.sss-panel-new-steerer {
		margin-left: auto;
		align-self: end;
		display: inline-flex;
		align-items: center;
		block-size: 28px;
		font-family: var(--font-mono, monospace);
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--status-steering-fg);
		text-decoration: underline;
		text-underline-offset: 2px;
		white-space: nowrap;
	}
	.sss-panel-new-steerer:hover {
		color: var(--text-1);
	}
	.sss-panel-new-steerer:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}

	.sss-panel-fields {
		display: flex;
		flex-wrap: wrap;
		align-items: end;
		gap: var(--space-3, 12px);
	}
	.sss-panel-fields :global(.sss-panel-field) {
		flex: 0 1 200px;
		min-inline-size: 0;
	}

	.sss-panel-actions {
		display: flex;
		align-items: center;
		gap: var(--space-2, 8px);
	}

	.sss-common {
		font-family: var(--font-mono, monospace);
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--text-3);
	}

	.sss-inline-error {
		margin: 0;
		font-family: var(--font-mono, monospace);
		font-size: max(11px, var(--text-floor, 0px));
		color: var(--status-danger-fg);
	}
</style>
