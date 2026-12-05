<script lang="ts">
	import { onMount } from 'svelte';
	import { TriangleAlert } from '@lucide/svelte';
	import { ApiError } from '$lib/api';
	import SettingsSection from './SettingsSection.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import { Button } from '$lib/components/ui/button';
	import { Switch } from '$lib/components/ui/switch';
	import { Select } from '$lib/components/ui/select';
	import Field from '$lib/components/ui/field/field.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import { formatSastDay } from '$lib/time';
	import { effectText, readGate } from './guardGate';
	import { questionName } from './guardCalibration';
	import {
		WRITABLE_MODES,
		formatRate,
		getGuard,
		getGuardMetrics,
		setGuardMode,
		setGuardToggle
	} from '$lib/api/guard';
	import type { GuardMetrics, GuardMode, GuardQuestion, GuardSummary } from '$lib/api/guard';
	import {
		demoteQuestion,
		getSteerQuestions,
		promoteQuestion,
		setHoldback
	} from '$lib/api/steerQuestions';
	import type { SteerQuestionStatus, SteerQuestionsResponse } from '$lib/api/steerQuestions';

	const MODES: GuardMode[] = ['off', 'shadow', 'append', 'wake'];

	let summary = $state<GuardSummary | null>(null);
	let metrics = $state<GuardMetrics | null>(null);
	let loadError = $state<string | null>(null);
	/** The proxy answers 404 when no `turn-guard` steerer row exists; Retry cannot change that. */
	let rowMissing = $state(false);
	let rowError = $state<Record<string, string | null>>({});
	let promotion = $state<SteerQuestionsResponse | null>(null);
	let overrideReason = $state<Record<string, string>>({});
	let holdbackInput = $state<Record<string, string>>({});
	/** A failing gate shows its override reason only after Promote is pressed on that target. */
	let overriding = $state<Record<string, boolean>>({});

	async function load(): Promise<void> {
		try {
			summary = await getGuard();
			metrics = await getGuardMetrics();
			promotion = await getSteerQuestions().catch(() => null);
			loadError = null;
			rowMissing = false;
		} catch (e) {
			rowMissing = e instanceof ApiError && e.status === 404;
			loadError = e instanceof Error ? e.message : String(e);
		}
	}

	async function changeMode(question: GuardQuestion, mode: GuardMode): Promise<void> {
		try {
			await setGuardMode(question, mode);
			rowError[question] = null;
			await load();
		} catch (e) {
			rowError[question] = e instanceof Error ? e.message : String(e);
		}
	}

	async function toggle(): Promise<void> {
		if (!summary) return;
		try {
			await setGuardToggle(!summary.enabled);
			await load();
		} catch (e) {
			loadError = e instanceof Error ? e.message : String(e);
		}
	}

	function statusFor(question: string): SteerQuestionStatus | null {
		return promotion?.questions.find((q) => q.question === question) ?? null;
	}

	async function act(question: string, run: () => Promise<unknown>): Promise<void> {
		try {
			await run();
			rowError[question] = null;
			await load();
		} catch (e) {
			rowError[question] = e instanceof Error ? e.message : String(e);
		}
	}

	function promoteTo(question: string, target: string): Promise<void> {
		const id = promotion?.steerer_id ?? 0;
		overriding[`${question}:${target}`] = false;
		return act(question, () => promoteQuestion(id, question, target, overrideReason[question]));
	}

	function demoteToShadow(question: string): Promise<void> {
		const id = promotion?.steerer_id ?? 0;
		return act(question, () =>
			demoteQuestion(id, question, 'shadow', 'operator demotion from the panel')
		);
	}

	function saveHoldback(question: string): Promise<void> {
		const id = promotion?.steerer_id ?? 0;
		const raw = (holdbackInput[question] ?? '').trim();
		return act(question, async () => {
			await setHoldback(id, question, raw === '' ? null : Number(raw));
			delete holdbackInput[question];
		});
	}

	/** One line for a value every question shares; a question shows it itself only where it differs. */
	const sharedCounts = $derived.by(() => {
		const qs = summary?.questions ?? [];
		const first = qs[0]?.counts_24h;
		if (
			!first ||
			qs.some(
				(q) => q.counts_24h.rows !== first.rows || q.counts_24h.would_fire !== first.would_fire
			)
		)
			return null;
		return `last 24 h: ${first.rows} checked, ${first.would_fire} would have fired`;
	});
	const sharedEffect = $derived.by(() => {
		const sts = (summary?.questions ?? []).map((q) => statusFor(q.question));
		if (sts.length === 0 || sts.some((st) => st === null)) return null;
		const texts = new Set(sts.map((st) => effectText(st!.effect.status)));
		return texts.size === 1 ? [...texts][0]! : null;
	});

	function metricsFor(question: string) {
		return (metrics?.metrics ?? []).filter((m) => m.question === question);
	}

	onMount(() => {
		void load();
	});
</script>

<SettingsSection
	title="Turn guard"
	id="turn-guard"
	testId="guard-questions"
	help="Asks four guard questions at the end of a turn. Each question has its own mode: shadow records its answers, append adds a note to the next turn, wake resumes an idle session. A promotion applies to fires within a minute; a demotion also cancels pending wakes at the next tick after that."
>
	{#snippet action()}
		{#if summary}
			<Tooltip
				text="Rubric {summary.rubric_version}, gate {summary.gate_version}, labeller {summary.labeller_version}."
			>
				{#snippet child({ props })}
					<span class="gq-versions" {...props}>
						Labeller {summary!.labeller.state.replaceAll('_', ' ')}
					</span>
				{/snippet}
			</Tooltip>
			<Switch
				bind:checked={() => summary!.enabled, () => void toggle()}
				aria-label="Turn guard"
				data-guard-toggle
			/>
		{/if}
	{/snippet}
	{#if rowMissing}
		<div class="gq-pad gq-missing" data-guard-missing role="status">
			<TriangleAlert class="gq-missing-icon" size={14} aria-hidden="true" />
			<div>
				<p class="gq-missing-title">
					No turn-guard steerer exists, so there are no guard questions.
				</p>
				<p class="gq-line">
					The proxy creates it only in its database migrations, and a migration skips a name that
					was deleted. Restore the row in the database, then reload this page.
				</p>
			</div>
		</div>
	{:else if loadError}
		<div class="gq-pad">
			<LoadErrorBanner
				title="Could not load the guard"
				detail={loadError}
				onRetry={() => void load()}
			/>
		</div>
	{:else if summary}
		{#if metrics}
			<div class="gq-audit">
				<p
					class="gq-line"
					class:gq-audit--fires={metrics.audit.audit_set_fires > 0}
					data-guard-audit
				>
					{metrics.audit.audit_set_fires.toLocaleString('en-GB')} would have fired on {metrics.audit.audit_set_sessions.toLocaleString(
						'en-GB'
					)} seat and template sessions since {formatSastDay(metrics.since)}
				</p>
				{#if sharedCounts || sharedEffect}
					<p class="gq-line">
						{[sharedCounts, sharedEffect].filter(Boolean).join(' · ')}
					</p>
				{/if}
			</div>
		{/if}
		{#each summary.questions as q (q.question)}
			{@const st = statusFor(q.question)}
			<article class="gq-q" data-guard-question={q.question}>
				<div class="gq-head">
					<Tooltip
						text="{q.question} (confidence {q.confidence_threshold ??
							'default'}, promotion bar {q.bar}). {q.dependency_state}."
					>
						{#snippet child({ props })}
							<span class="gq-name" {...props}>{questionName(q.question)}</span>
						{/snippet}
					</Tooltip>
					<span class="gq-mode-cell">
						<Tooltip text="Append and wake are set with Promote below, not here (JC17).">
							{#snippet child({ props })}
								<span {...props}>
									<Select
										class="gq-mode"
										aria-label={`Mode for ${questionName(q.question)}`}
										value={q.mode}
										options={MODES.map((m) => ({
											value: m,
											disabled: !WRITABLE_MODES.includes(m)
										}))}
										onchange={(e) =>
											void changeMode(
												q.question,
												(e.currentTarget as HTMLSelectElement).value as GuardMode
											)}
									/>
								</span>
							{/snippet}
						</Tooltip>
						{#if sharedCounts === null}
							<span class="gq-line gq-counts">
								last 24 h: {q.counts_24h.rows} checked, {q.counts_24h.would_fire} would have fired
							</span>
						{/if}
					</span>
					<span class="gq-end">
						{#if st && (st.policy.mode === 'append' || st.policy.mode === 'wake')}
							<Button variant="outline" size="sm" onclick={() => void demoteToShadow(q.question)}>
								Demote to shadow
							</Button>
						{/if}
					</span>
				</div>
				{#each metricsFor(q.question) as m (m.trigger_point)}
					<p class="gq-line gq-wide" data-guard-metric={`${m.question}:${m.trigger_point}`}>
						{m.trigger_point.replaceAll('_', ' ')}: precision {formatRate(m.precision)} · recall
						{m.recall === null ? 'not measured yet' : `${Math.round(m.recall * 100)}%`} · labelled {m
							.funnel.labelled} of {m.funnel.rows}
					</p>
				{/each}
				{#if st}
					<div class="gq-actions" data-guard-promotion={q.question}>
						{#each st.bar.targets as target (target)}
							{@const gate = readGate(st.gate[target])}
							{@const key = `${q.question}:${target}`}
							<div class="gq-row" data-gate-target={target}>
								<Tooltip text={gate.tip}>
									{#snippet child({ props })}
										<span class="gq-line gq-wide" {...props}>
											{target[0]!.toUpperCase() + target.slice(1)}: {gate.text}
										</span>
									{/snippet}
								</Tooltip>
								<span class="gq-end">
									<Button
										variant="outline"
										size="sm"
										aria-label={`Promote ${questionName(q.question)} to ${target}`}
										onclick={() =>
											gate.passes
												? void promoteTo(q.question, target)
												: (overriding[key] = !overriding[key])}
									>
										Promote
									</Button>
								</span>
							</div>
							{#if overriding[key] && !gate.passes}
								<div class="gq-row gq-override">
									<Field
										class="gq-reason"
										label="Override reason"
										aria-label={`Override reason for ${questionName(q.question)} to ${target}`}
										bind:value={
											() => overrideReason[q.question] ?? '',
											(v) => (overrideReason[q.question] = v)
										}
									/>
									<span class="gq-end">
										<Button
											variant="outline"
											size="sm"
											disabled={!(overrideReason[q.question] ?? '').trim()}
											onclick={() => void promoteTo(q.question, target)}
										>
											Promote anyway
										</Button>
									</span>
								</div>
							{/if}
						{/each}
						<div class="gq-row gq-row--hold">
							<span class="gq-hold">
								<Field
									class="gq-holdback"
									label="Holdback"
									aria-label={`Holdback percent for ${questionName(q.question)}`}
									inputmode="numeric"
									bind:value={
										() => holdbackInput[q.question] ?? String(st.effective_holdback_pct),
										(v) => (holdbackInput[q.question] = v)
									}
								/>
								<span class="gq-line">%</span>
								<span class="gq-line gq-stats">
									{st.live.arms.treated} treated, {st.live.arms.holdback} held back{sharedEffect ===
									null
										? ` · ${effectText(st.effect.status)}`
										: ''}
									· {st.promotions.length}
									{st.promotions.length === 1 ? 'mode change' : 'mode changes'}
								</span>
							</span>
							<span class="gq-end">
								<Button
									variant="outline"
									size="sm"
									disabled={(holdbackInput[q.question] ?? String(st.effective_holdback_pct)) ===
										String(st.effective_holdback_pct)}
									onclick={() => void saveHoldback(q.question)}
								>
									Set
								</Button>
							</span>
						</div>
					</div>
				{/if}
				{#if rowError[q.question]}
					<p class="gq-error" role="alert">{rowError[q.question]}</p>
				{/if}
			</article>
		{/each}
		<p class="gq-line gq-foot">
			Calls per day {summary.settings.max_calls_per_day} · labelling calls per day {summary.settings
				.max_label_calls_per_day}
			· recall sample {summary.settings.recall_sample_pct}%
		</p>
	{/if}
</SettingsSection>

<style>
	.gq-missing {
		display: flex;
		align-items: flex-start;
		gap: var(--space-2);
	}
	.gq-missing :global(.gq-missing-icon) {
		flex-shrink: 0;
		margin-top: 3px;
		color: var(--status-warning-fg);
	}
	.gq-missing-title {
		margin: 0;
		font-size: var(--text-sm);
		font-weight: 600;
		color: var(--status-warning-fg);
	}
	.gq-pad {
		padding: var(--space-3) calc(var(--edge-md) + var(--space-2));
	}
	.gq-versions,
	.gq-line {
		margin: 0;
		font-family: var(--font-mono);
		font-size: var(--text-sm);
		color: var(--text-2);
		line-height: 1.5;
		overflow-wrap: anywhere;
	}
	.gq-versions {
		color: var(--text-3);
		margin-inline-end: 12px;
		cursor: help;
	}
	.gq-audit {
		display: flex;
		flex-direction: column;
		gap: 2px;
		padding: 10px 20px;
		border-bottom: 1px solid var(--border-subtle);
		color: var(--text-3);
	}
	.gq-audit--fires {
		color: var(--status-danger-fg);
	}
	.gq-q {
		--gq-cols: 22.5rem minmax(0, 1fr) 11rem;
		display: flex;
		flex-direction: column;
		gap: 6px;
		padding: 14px 20px;
		border-bottom: 1px solid var(--border-subtle);
	}
	.gq-head,
	.gq-row {
		display: grid;
		grid-template-columns: var(--gq-cols);
		align-items: center;
		gap: 8px 12px;
	}
	.gq-actions {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}
	.gq-wide,
	.gq-hold,
	.gq-row :global(.gq-reason) {
		grid-column: 1 / 3;
	}
	/* The holdback line runs under the Set column too, so its stats stay on one line; Set sits at the end. */
	.gq-row--hold .gq-hold {
		grid-column: 1 / 4;
		grid-row: 1;
		padding-inline-end: 4.5rem;
	}
	.gq-row--hold .gq-end {
		grid-row: 1;
	}
	.gq-hold {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px 4px;
	}
	.gq-stats {
		margin-inline-start: 16px;
	}
	.gq-mode-cell {
		grid-column: 2;
		display: flex;
		align-items: center;
		gap: 12px;
	}
	.gq-counts {
		white-space: nowrap;
	}
	.gq-end {
		grid-column: 3;
		justify-self: end;
	}
	.gq-name {
		font-size: 13px;
		font-weight: 600;
		color: var(--text-strong);
		cursor: help;
	}
	.gq-q :global(.gq-mode) {
		inline-size: 9rem;
	}
	.gq-q :global(.gq-reason) {
		flex-direction: row;
		align-items: center;
		gap: 12px;
		max-inline-size: 36rem;
	}
	.gq-q :global(.gq-holdback) {
		flex-direction: row;
		align-items: center;
		gap: 8px;
	}
	.gq-q :global(.gq-holdback .fld__frame) {
		inline-size: 4.5rem;
		flex: 0 0 4.5rem;
	}
	.gq-error {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--status-danger-fg);
	}
	.gq-foot {
		padding: 10px 20px;
		color: var(--text-3);
	}
</style>
