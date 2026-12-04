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
		return act(question, () => setHoldback(id, question, raw === '' ? null : Number(raw)));
	}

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
			<span class="gq-versions">
				{summary.rubric_version} · {summary.gate_version} · labeller {summary.labeller.state}
			</span>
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
			<p
				class="gq-line gq-audit"
				class:gq-audit--fires={metrics.audit.audit_set_fires > 0}
				data-guard-audit
			>
				{metrics.audit.audit_set_fires} would-fires on {metrics.audit.audit_set_sessions} seat and template
				sessions since {metrics.since.split('T')[0]}
			</p>
		{/if}
		{#each summary.questions as q (q.question)}
			<article class="gq-q" data-guard-question={q.question}>
				<div class="gq-head">
					<span class="gq-name">{q.question.replaceAll('_', ' ')}</span>
					<Select
						class="gq-mode"
						aria-label={`Mode for ${q.question}`}
						value={q.mode}
						options={MODES.map((m) => ({
							value: m,
							label: WRITABLE_MODES.includes(m) ? m : `${m} (JC17)`,
							disabled: !WRITABLE_MODES.includes(m)
						}))}
						onchange={(e) =>
							void changeMode(
								q.question,
								(e.currentTarget as HTMLSelectElement).value as GuardMode
							)}
					/>
					<span class="gq-line">{q.dependency_state}</span>
				</div>
				<p class="gq-line">
					last 24 h: {q.counts_24h.rows} evaluations, {q.counts_24h.would_fire} would-fire · threshold
					{q.confidence_threshold}
					· bar {q.bar}
				</p>
				{#each metricsFor(q.question) as m (m.trigger_point)}
					<p class="gq-line" data-guard-metric={`${m.question}:${m.trigger_point}`}>
						{m.trigger_point}: precision {formatRate(m.precision)} · recall
						{m.recall === null ? 'n/a' : `${Math.round(m.recall * 100)}%`} · labelled {m.funnel
							.labelled} of {m.funnel.rows}
					</p>
				{/each}
				{#if statusFor(q.question)}
					{@const st = statusFor(q.question)!}
					<div class="gq-actions" data-guard-promotion={q.question}>
						{#each st.bar.targets as target (target)}
							{@const g = st.gate[target]}
							<span class="gq-line" data-gate-target={target}>
								{target}: {g?.passes
									? 'gate passes'
									: `gate fails (${(g?.reasons ?? []).join('; ')})`}
							</span>
							<Button
								variant="outline"
								size="sm"
								disabled={!g?.passes && !(overrideReason[q.question] ?? '').trim()}
								onclick={() => void promoteTo(q.question, target)}
							>
								Promote to {target}
							</Button>
						{/each}
						<Field
							class="gq-reason"
							placeholder="Override reason"
							aria-label={`Override reason for ${q.question}`}
							bind:value={
								() => overrideReason[q.question] ?? '', (v) => (overrideReason[q.question] = v)
							}
						/>
						{#if st.policy.mode === 'append' || st.policy.mode === 'wake'}
							<Button variant="outline" size="sm" onclick={() => void demoteToShadow(q.question)}>
								Demote to shadow
							</Button>
						{/if}
						<Field
							class="gq-holdback"
							placeholder={String(st.effective_holdback_pct)}
							aria-label={`Holdback percent for ${q.question}`}
							bind:value={
								() => holdbackInput[q.question] ?? '', (v) => (holdbackInput[q.question] = v)
							}
						/>
						<Button variant="outline" size="sm" onclick={() => void saveHoldback(q.question)}>
							Set holdback
						</Button>
						<span class="gq-line">
							arms {st.live.arms.treated} treated / {st.live.arms.holdback} held back · effect {st
								.effect.status}
							· {st.promotions.length} promotion changes
						</span>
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
	}
	.gq-audit {
		padding: 10px 20px;
		border-bottom: 1px solid var(--border-subtle);
		color: var(--text-3);
	}
	.gq-audit--fires {
		color: var(--status-danger-fg);
	}
	.gq-q {
		display: flex;
		flex-direction: column;
		gap: 6px;
		padding: 14px 20px;
		border-bottom: 1px solid var(--border-subtle);
	}
	.gq-head,
	.gq-actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px 12px;
	}
	.gq-name {
		font-size: 13px;
		font-weight: 600;
		color: var(--text-strong);
	}
	.gq-q :global(.gq-mode) {
		inline-size: 9rem;
	}
	.gq-q :global(.gq-reason) {
		inline-size: 12rem;
	}
	.gq-q :global(.gq-holdback) {
		inline-size: 4.5rem;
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
