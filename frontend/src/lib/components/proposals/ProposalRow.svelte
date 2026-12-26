<!--
@component
One lesson mike placed as a rule or an agent statement: the lesson and the prompt it came from, why
it was placed there, the file it belongs in and the text it would add, and the user's decision.
Every button is always present and is disabled when it does not apply. Under them one block of a
fixed height holds the reasons to decline while it waits, and what came of the decision after.
-->
<script lang="ts">
	import Badge from '$lib/components/shared/Badge.svelte';
	import AcceptChance from '$lib/components/shared/AcceptChance.svelte';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import { Button } from '$lib/components/ui/button';
	import { formatDay } from '$lib/components/eval/evalReview';
	import { scrollsItsText } from '$lib/scroll-utils';
	import ReasonChoices from '$lib/components/improvement/ReasonChoices.svelte';
	import { focusAfterAnswer } from '$lib/components/improvement/focusAfterAnswer';
	import type { DeclineReason, Proposal } from '$lib/api/proposals';
	import { DECLINE_LABEL, DECLINE_REASONS } from './declineReasons';
	import { proposalOutcome, proposalTarget } from './proposalTarget';

	type Decision = 'accept' | 'decline' | 'clear';

	let {
		proposal,
		busy = false,
		error = null,
		chance = null,
		showChance = false,
		declinedFor = null,
		onDecide
	}: {
		chance?: number | null;
		showChance?: boolean;
		proposal: Proposal;
		busy?: boolean;
		error?: string | null;
		/** The reason given on this visit; the API does not give it back. */
		declinedFor?: DeclineReason | null;
		onDecide: (decision: Decision, reason?: DeclineReason) => void;
	} = $props();

	const target = $derived(proposalTarget(proposal));
	const kindWord = $derived(proposal.placement === 'rule' ? 'Rule' : 'Agent');
	const stateText = $derived(
		proposal.decision === 'accepted'
			? 'Accepted'
			: proposal.decision === 'declined'
				? 'Declined'
				: 'Waiting on you'
	);
	const stateVariant = $derived(
		proposal.decision === 'accepted'
			? 'tag-green'
			: proposal.decision === 'declined'
				? 'chip-muted'
				: 'chip-warning'
	);
	const decision = $derived(proposal.decision);
	const outcome = $derived(proposalOutcome(proposal, target, declinedFor));

	let pressed = $state<Decision | null>(null);
	let reason = $state<DeclineReason | null>(null);
	let answerArea = $state<HTMLElement | null>(null);
	const buttons = $state<Record<Decision, HTMLElement | null>>({
		accept: null,
		decline: null,
		clear: null
	});

	const cannot = $derived<Record<Decision, boolean>>({
		accept: busy || decision === 'accepted',
		decline: busy || decision === 'declined',
		clear: busy || decision === null
	});

	function decide(next: Decision, because?: DeclineReason): void {
		if (cannot[next]) return;
		pressed = next;
		reason = because ?? null;
		if (because === undefined) onDecide(next);
		else onDecide(next, because);
	}

	// The reasons go once the proposal is decided, and the focus with them.
	$effect(() => {
		if (decision !== null && reason !== null) focusAfterAnswer([answerArea], buttons.decline);
	});

	const learned = $derived(formatDay(proposal.created_at) ?? proposal.created_at);
</script>

<article class="pr" data-slot="proposal-row" data-decision={decision ?? 'none'} data-answer-row>
	<header class="pr-head">
		<Badge variant="tag-default">{kindWord}</Badge>
		<h3 class="pr-title">
			Lesson {proposal.lesson_id}{proposal.topic ? `, ${proposal.topic}` : ''}
		</h3>
		<Badge variant={stateVariant}>{stateText}</Badge>
		<span class="pr-chance"><AcceptChance {chance} show={showChance} /></span>
	</header>

	<div class="pr-text" data-slot="proposal-text"><MarkdownText text={proposal.text} /></div>

	<dl class="pr-facts">
		<div>
			<dt>Learned</dt>
			<dd>{learned}, a {proposal.kind}</dd>
		</div>
		{#if proposal.agent_name}
			<div>
				<dt>Agent</dt>
				<dd>{proposal.agent_name}</dd>
			</div>
		{/if}
		{#if proposal.reason}
			<div class="pr-wide">
				<dt>Why it belongs in {proposal.placement === 'rule' ? 'a rule' : 'an agent'}</dt>
				<dd><MarkdownText text={proposal.reason} /></dd>
			</div>
		{/if}
		{#if proposal.user_prompt}
			<div class="pr-wide">
				<dt>What you said when it was learned</dt>
				<dd class="pr-said" {@attach scrollsItsText}>{proposal.user_prompt}</dd>
			</div>
		{/if}
	</dl>

	<section
		class="pr-change"
		aria-label={`Change to ${target.path} from lesson ${proposal.lesson_id}`}
	>
		<p class="pr-target">
			{target.creates ? 'Creates' : 'Adds to'} <code>{target.path}</code>
		</p>
		<pre class="pr-diff">{target.change}</pre>
	</section>

	{#snippet answer(value: Decision, text: string, variant: 'default' | 'outline' | 'ghost')}
		{@const saving = busy && pressed === value && reason === null}
		<Button
			bind:ref={buttons[value]}
			{variant}
			class={saving ? 'aria-disabled:opacity-100' : undefined}
			aria-disabled={cannot[value]}
			aria-busy={saving}
			onclick={() => decide(value)}
		>
			{text}
		</Button>
	{/snippet}
	<div class="pr-buttons" role="group" aria-label={`Your decision on lesson ${proposal.lesson_id}`}>
		{@render answer('accept', 'Accept', 'default')}
		{@render answer('decline', 'Decline', 'outline')}
		{@render answer('clear', 'Undo decision', 'ghost')}
	</div>
	<div class="pr-answer" bind:this={answerArea}>
		{#if outcome === null}
			<ReasonChoices
				label={DECLINE_LABEL}
				choices={DECLINE_REASONS}
				chosen={reason}
				locked={busy}
				saving={busy}
				{error}
				onPick={(because) => decide('decline', because)}
			/>
		{:else if error !== null}
			<p class="pr-outcome" data-error="true" role="alert">{error}</p>
		{:else}
			<p class="pr-outcome">{outcome}</p>
		{/if}
	</div>
</article>

<style>
	.pr {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--space-3) var(--space-4);
		background: var(--surface-card);
		border: 1px solid var(--border-default);
	}
	.pr-head {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		flex-wrap: wrap;
	}
	.pr-chance {
		margin-left: auto;
	}
	.pr-title {
		margin: 0;
		font-size: var(--text-base);
		font-weight: 600;
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	.pr-text {
		font-size: var(--text-sm);
	}
	.pr-facts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-5);
		margin: 0;
		font-size: var(--text-xs);
	}
	.pr-wide {
		flex-basis: 100%;
	}
	.pr-facts dt {
		color: var(--text-3);
	}
	.pr-facts dd {
		margin: 0;
		color: var(--text-1);
	}
	/* Some prompts are pages long; they scroll here so the decision stays within reach. The last
	   lines fade while there is more below, and come back with the focus, whose ring a mask would cut. */
	.pr-facts .pr-said {
		max-block-size: 9.5lh;
		overflow-y: auto;
		scrollbar-width: thin;
		scrollbar-color: var(--border-strong) transparent;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.pr-said:global([data-more]):not(:focus-visible) {
		mask-image: linear-gradient(#000 calc(100% - 2lh), transparent);
	}
	.pr-said:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.pr-change {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		font-size: var(--text-xs);
	}
	.pr-target {
		margin: 0;
		color: var(--text-3);
	}
	.pr-target code {
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
	.pr-diff {
		margin: 0;
		padding: var(--space-2) var(--space-3);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		font-family: var(--font-mono);
		color: var(--status-success-fg);
		background: var(--surface-2);
		border: 1px solid var(--border-default);
	}
	.pr-buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	/* The height of the reasons with their line for a refusal, whatever stands here. */
	.pr-answer {
		min-block-size: calc(1.75rem + var(--space-1) + 1.4 * var(--text-xs));
	}
	.pr-outcome {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.pr-outcome[data-error='true'] {
		color: var(--status-danger-fg);
	}
</style>
