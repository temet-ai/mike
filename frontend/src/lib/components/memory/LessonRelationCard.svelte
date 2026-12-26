<!--
@component
One relation between two lessons: what mike says they are to each other, both lessons in full, the
answer to it and the evidence. Rejecting can say in the same press what they are instead. The answer
line and the line under it keep their height, so an answer or a refusal moves nothing.
-->
<script lang="ts">
	import InlineMarkdown from '$lib/components/shared/InlineMarkdown.svelte';
	import ReasonChoices from '$lib/components/improvement/ReasonChoices.svelte';
	import { focusAfterAnswer } from '$lib/components/improvement/focusAfterAnswer';
	import { formatDay } from '$lib/components/eval/evalReview';
	import { Button } from '$lib/components/ui/button';
	import {
		describeRelationMethod,
		relationStatusTone,
		isDecidableRelation,
		type LessonRelation,
		type RightKind
	} from '$lib/api/memoryFeedback';
	import { formatRelative, formatClockAbsolute } from '$lib/time';
	import { otherKinds, rejectLabel, relationClaim } from './relationWords';

	interface Props {
		relation: LessonRelation;
		onConfirm?: (relation: LessonRelation) => void;
		onReject?: (relation: LessonRelation, rightKind?: RightKind) => void;
		deciding?: boolean;
		decideError?: string | null;
		/** What the answer given on this visit did. */
		result?: string | null;
	}

	let {
		relation,
		onConfirm,
		onReject,
		deciding = false,
		decideError = null,
		result = null
	}: Props = $props();

	const claimId = $props.id();
	const canDecide = $derived(isDecidableRelation(relation.status) && (!!onConfirm || !!onReject));
	const evidenceEntries = $derived(Object.entries(relation.evidence_json ?? {}));
	const evidenceJsonText = $derived(
		evidenceEntries.length > 0 ? JSON.stringify(relation.evidence_json, null, 2) : null
	);
	let pressed = $state<'confirm' | 'reject' | RightKind | null>(null);
	const happenedAt = $derived(relation.decided_at ?? relation.proposed_at);
	/** The answer given on this card is the one that is stored. */
	const answeredHere = $derived(
		result !== null &&
			pressed !== null &&
			relation.status === (pressed === 'confirm' ? 'confirmed' : 'rejected')
	);
	const happened = $derived.by(() => {
		if (relation.decided_at === null) return 'proposed';
		return relation.decided_by === 'operator' ? 'answered' : 'decided';
	});
	const when = $derived(
		answeredHere ? 'answered just now' : `${happened} ${formatRelative(happenedAt)}`
	);

	let card = $state<HTMLElement | null>(null);
	let answerLine = $state<HTMLElement | null>(null);
	const pressedKind = $derived(pressed === 'confirm' || pressed === 'reject' ? null : pressed);

	function confirm(): void {
		if (deciding) return;
		pressed = 'confirm';
		onConfirm?.(relation);
	}
	function reject(rightKind?: RightKind): void {
		if (deciding) return;
		pressed = rightKind ?? 'reject';
		if (rightKind === undefined) onReject?.(relation);
		else onReject?.(relation, rightKind);
	}

	// Only the card that was answered here takes the focus, not one paged back to.
	$effect(() => {
		if (result !== null && pressed !== null) focusAfterAnswer([answerLine], card);
	});
</script>

{#snippet lesson(id: number, createdAt: string, text: string)}
	{@const day = formatDay(createdAt)}
	<div class="lrc-compare-cell">
		<span class="lrc-compare-label">Lesson {id}{day ? ` · ${day}` : ''}</span>
		<p class="lrc-compare-text" data-lesson-text><InlineMarkdown {text} /></p>
	</div>
{/snippet}

<article
	bind:this={card}
	class="lrc-card"
	data-design="funk"
	data-status={relation.status}
	data-augmented-ui="tl-clip br-clip border"
	data-relation-id={relation.id}
	data-answer-row
	aria-labelledby={claimId}
	tabindex="-1"
>
	<header class="lrc-head">
		<h3 class="lrc-claim" id={claimId}>{relationClaim(relation)}</h3>
		{#if relation.status !== 'proposed'}
			<span class="badge-nx badge-{relationStatusTone(relation.status)}">{relation.status}</span>
		{/if}
	</header>

	<div class="lrc-compare-grid">
		{@render lesson(
			relation.from_lesson_id,
			relation.from_lesson_created_at,
			relation.from_lesson_text
		)}
		{@render lesson(relation.to_lesson_id, relation.to_lesson_created_at, relation.to_lesson_text)}
	</div>

	{#if canDecide || result !== null}
		<div class="lrc-answer" bind:this={answerLine}>
			{#if canDecide}
				{#if onConfirm}
					<Button
						size="sm"
						class={pressed === 'confirm' ? 'aria-disabled:opacity-100' : undefined}
						aria-disabled={deciding}
						aria-busy={deciding && pressed === 'confirm'}
						onclick={confirm}
					>
						Confirm
					</Button>
				{/if}
				{#if onReject}
					<Button
						size="sm"
						variant="outline"
						class={pressed === 'reject' ? 'aria-disabled:opacity-100' : undefined}
						aria-disabled={deciding}
						aria-busy={deciding && pressed === 'reject'}
						onclick={() => reject()}
					>
						Reject
					</Button>
					<div class="lrc-reasons">
						<ReasonChoices
							label={rejectLabel(relation)}
							choices={otherKinds(relation.kind)}
							chosen={pressedKind}
							locked={deciding}
							saving={deciding}
							onPick={reject}
						/>
					</div>
				{/if}
			{:else}
				<p class="lrc-result">{result}</p>
			{/if}
		</div>
	{/if}

	<p class="lrc-foot" class:lrc-foot--refused={decideError !== null}>
		{#if decideError !== null}
			<span role="alert">{decideError}</span>
		{:else}
			{describeRelationMethod(relation.method)} ·
			<span title={formatClockAbsolute(happenedAt)}>{when}</span>
		{/if}
	</p>

	<div class="lrc-evidence">
		<span class="lrc-evidence__label">Evidence</span>
		<dl class="lrc-evidence-list">
			{#if relation.candidate_distance !== null}
				<dt>Candidate distance</dt>
				<dd>
					{relation.candidate_distance.toFixed(4)}
					<span class="lrc-evidence__hint">
						— nominated this pair for comparison only; it did not decide the kind or direction
					</span>
				</dd>
			{/if}
			{#if relation.proposer_model}
				<dt>Proposer</dt>
				<dd>{relation.proposer_model}</dd>
			{/if}
			{#if relation.proposer_rationale}
				<dt>Proposer rationale</dt>
				<dd class="lrc-rationale"><InlineMarkdown text={relation.proposer_rationale} /></dd>
			{/if}
			{#if relation.adjudicator_model}
				<dt>Adjudicator</dt>
				<dd>
					{relation.adjudicator_model}
					{#if relation.adjudicator_agrees !== null}
						<span class="badge-nx badge-{relation.adjudicator_agrees ? 'active' : 'error'}">
							{relation.adjudicator_agrees ? 'agreed' : 'disagreed'}
						</span>
					{/if}
				</dd>
			{/if}
			{#if relation.adjudicator_rationale}
				<dt>Adjudicator rationale</dt>
				<dd class="lrc-rationale"><InlineMarkdown text={relation.adjudicator_rationale} /></dd>
			{/if}
		</dl>
		{#if evidenceJsonText}
			<pre class="lrc-evidence-json">{evidenceJsonText}</pre>
		{/if}
	</div>
</article>

<style>
	.lrc-card {
		--edge: var(--edge-sm);
		--aug-tl: var(--edge);
		--aug-br: var(--edge);
		--aug-border-all: var(--hairline);
		--aug-border-bg: var(--edge-line);
		background: var(--edge-surface);
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--edge-pad, calc(var(--edge) + var(--space-1)));
	}

	.lrc-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
		flex-wrap: wrap;
	}

	.lrc-card[data-status='proposed'] {
		--signal: var(--signal-info);
		--signal-edge: var(--blue-border);
	}
	.lrc-card[data-status='contested'] {
		--signal: var(--signal-warn);
		--signal-edge: var(--yellow-border);
	}
	.lrc-card[data-status='confirmed'] {
		--signal: var(--signal-complete);
		--signal-edge: var(--green-border);
	}
	.lrc-card[data-status='rejected'] {
		--signal: var(--signal-error);
		--signal-edge: var(--red-border);
	}
	.lrc-card[data-status] {
		--aug-border-bg: linear-gradient(135deg, var(--signal-edge), var(--line) 55%);
	}

	.lrc-card:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}

	.lrc-claim {
		margin: 0;
		font-size: var(--text-sm);
		font-weight: var(--weight-medium);
		color: var(--text-1);
	}

	/* As high as a size="sm" Button, also when the result stands in place of the controls. */
	.lrc-answer {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		min-block-size: 1.75rem;
	}
	.lrc-reasons {
		min-width: 0;
		margin-left: var(--space-2);
	}
	.lrc-result {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-1);
	}

	.lrc-foot {
		margin: 0;
		min-block-size: 1lh;
		font-size: var(--text-xs);
		color: var(--text-3);
		overflow-wrap: anywhere;
	}
	.lrc-foot--refused {
		color: var(--status-danger-fg);
	}

	.lrc-compare-grid {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 1px;
		background: var(--border-default);
		border: 1px solid var(--border-default);
		border-radius: 4px;
		overflow: hidden;
	}
	.lrc-compare-cell {
		display: flex;
		flex-direction: column;
		gap: 4px;
		padding: 8px;
		background: var(--surface-card);
		min-width: 0;
	}
	.lrc-compare-label {
		font-size: var(--text-label);
		text-transform: uppercase;
		letter-spacing: 0.04em;
		color: var(--text-2);
	}
	.lrc-compare-text {
		margin: 0;
		white-space: pre-wrap;
		word-break: break-word;
		font-size: max(12px, var(--text-floor, 0px));
		line-height: 1.5;
		color: var(--text-1);
	}

	.lrc-evidence {
		display: flex;
		flex-direction: column;
		gap: 6px;
		border-top: 1px solid var(--border-default);
		padding-top: 8px;
	}
	.lrc-evidence__label {
		font-size: var(--text-label);
		text-transform: uppercase;
		letter-spacing: 0.04em;
		color: var(--text-2);
	}
	.lrc-evidence__hint {
		color: var(--text-faint);
		font-style: italic;
	}

	.lrc-evidence-list {
		display: grid;
		grid-template-columns: max-content 1fr;
		gap: 4px 8px;
		margin: 0;
		font-size: var(--text-label);
	}
	.lrc-evidence-list dt {
		color: var(--text-2);
		text-transform: uppercase;
		letter-spacing: 0.04em;
	}
	.lrc-evidence-list dd {
		margin: 0;
		color: var(--text-1);
	}
	.lrc-rationale {
		white-space: pre-wrap;
		word-break: break-word;
		font-family: inherit;
	}

	.lrc-evidence-json {
		margin: 0;
		white-space: pre-wrap;
		word-break: break-word;
		font-family: var(--font-mono, monospace);
		font-size: var(--text-label);
		color: var(--text-2);
		background: var(--surface-2);
		border-radius: 4px;
		padding: 6px 8px;
	}

	@media (max-width: 640px) {
		.lrc-compare-grid {
			grid-template-columns: 1fr;
		}
	}
</style>
