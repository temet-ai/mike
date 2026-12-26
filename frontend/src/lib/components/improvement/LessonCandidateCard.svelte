<!--
@component
One lesson candidate as a compact band of the Lessons list: the rule in full (click it to expand),
Approve and Reject beside it, and a source line under it. Expanding reveals what you asked and your
correction, both in full, plus links to the full lesson and the turn. A lesson from a session's own
find shows that find in place of a correction, as the session's words. A decided lesson stays where
it is, as open or closed as it was, and shows "Approved" or "Rejected" in the footprint the buttons
held. Its reasons stay, locked, until it is closed.
-->
<script module lang="ts">
	export type CandidateState = 'waiting' | 'approved' | 'rejected';
</script>

<script lang="ts">
	import type { ResolvedPathname } from '$app/types';
	import { tick } from 'svelte';
	import { ArrowUpRight } from '@lucide/svelte';
	import { Button } from '$lib/components/ui/button';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import EvalQuote from '$lib/components/eval/EvalQuote.svelte';
	import { formatDay } from '$lib/components/eval/evalReview';
	import { disclose } from '$lib/components/ui/motion';
	import { failureOf } from '$lib/decisions/loaded.svelte';
	import type { LessonCandidate, LessonKind, RejectReason } from '$lib/api/improvement';
	import ReasonChoices from './ReasonChoices.svelte';
	import { focusAfterAnswer } from './focusAfterAnswer';
	import { REJECT_LABEL, REJECT_NOTE, rejectReasons } from './rejectReasons';

	interface Props {
		candidate: LessonCandidate;
		detailHref: ResolvedPathname;
		showSession?: boolean;
		decision?: CandidateState;
		busy: boolean;
		onApprove: () => Promise<void>;
		onReject: (reason: RejectReason, note?: string) => Promise<void>;
	}

	const {
		candidate,
		detailHref,
		showSession = true,
		decision = 'waiting',
		busy,
		onApprove,
		onReject
	}: Props = $props();

	const KIND_WORD: Record<LessonKind, string> = {
		preference: 'Preference',
		correction: 'Correction',
		warning: 'Warning',
		convention: 'Convention'
	};

	const isFind = $derived((candidate.foundMissing ?? null) !== null);
	const finds = $derived(candidate.findCount ?? 0);
	const corrections = $derived(candidate.evidenceCount - finds);

	const bodyId = $derived(`lcb-body-${candidate.id}`);
	const day = $derived(formatDay(candidate.createdAt) ?? candidate.createdAt);
	const earlier = $derived(corrections - 1);
	const counted = $derived(
		[counting(corrections, 'correction'), counting(finds, 'find')]
			.filter((c) => c !== '')
			.join(', ')
	);

	let open = $state(false);
	let rejecting = $state(false);
	let otherNote = $state('');
	let chosen = $state<RejectReason | null>(null);
	let saving = $state<'approve' | 'reject' | null>(null);
	let refusal = $state<string | null>(null);

	let actions = $state<HTMLElement | null>(null);
	let reasons = $state<HTMLElement | null>(null);
	let header = $state<HTMLElement | null>(null);
	let rejectButton = $state<HTMLElement | null>(null);

	const waiting = $derived(decision === 'waiting');
	const locked = $derived(busy || saving !== null || !waiting);
	const reasonsShown = $derived(open && rejecting);

	function counting(n: number, word: string): string {
		return n > 0 ? `${n} ${word}${n === 1 ? '' : 's'}` : '';
	}

	function toggle(): void {
		open = !open;
		if (open && !waiting) rejecting = false;
	}

	function toggleReject(): void {
		if (locked) return;
		refusal = null;
		rejecting = !reasonsShown;
		if (rejecting) open = true;
	}

	function closeOnEscape(event: KeyboardEvent): void {
		if (event.key !== 'Escape' || locked) return;
		event.stopPropagation();
		rejecting = false;
		rejectButton?.focus({ preventScroll: true });
	}

	async function answer(as: 'approve' | 'reject', send: () => Promise<void>): Promise<void> {
		saving = as;
		refusal = null;
		try {
			await send();
			await tick();
			// It had been approved already, so the reason picked here was not kept.
			if (decision === 'approved') chosen = null;
			focusAfterAnswer([actions, reasons], header);
		} catch (e) {
			refusal = failureOf(e).message;
		} finally {
			saving = null;
		}
	}

	function approve(): void {
		if (locked) return;
		chosen = null;
		void answer('approve', onApprove);
	}

	function reject(reason: RejectReason): void {
		if (locked) return;
		chosen = reason;
		const note = reason === 'other' ? otherNote.trim() || undefined : undefined;
		void answer('reject', () => onReject(reason, note));
	}
</script>

<article
	class="lcb"
	data-slot="lesson-candidate-card"
	data-state={decision}
	aria-label="Lesson waiting on you"
>
	<div class="band-hd-wrap lcb-hd">
		<button
			bind:this={header}
			type="button"
			class="band-hd band-hd--top"
			aria-expanded={open}
			aria-controls={bodyId}
			onclick={toggle}
		>
			<DisclosureMarker {open} size={10} />
			<span class="lcb-rule">{candidate.text}</span>
		</button>
		<div class="lcb-act" bind:this={actions}>
			{#if waiting}
				<Button
					size="sm"
					variant="default"
					class={saving === 'approve' ? 'aria-disabled:opacity-100' : undefined}
					aria-disabled={locked}
					aria-busy={saving === 'approve'}
					onclick={approve}
				>
					Approve
				</Button>
				<Button
					bind:ref={rejectButton}
					size="sm"
					variant="outline"
					aria-disabled={locked}
					aria-expanded={reasonsShown}
					aria-controls={bodyId}
					onclick={toggleReject}
				>
					Reject
				</Button>
			{:else}
				<span class="lcb-done" data-state={decision}>
					{decision === 'approved' ? 'Approved' : 'Rejected'}
				</span>
			{/if}
		</div>
	</div>
	{#if refusal !== null && !reasonsShown}
		<p class="lcb-src lcb-src--refused" role="alert">{refusal}</p>
	{:else}
		<p class="lcb-src">
			{#if !isFind}
				<span class="lcb-kind">{KIND_WORD[candidate.kind]}</span>
			{/if}
			{#if candidate.source === 'directive'}
				<span>· from a directive you approved</span>
			{:else if showSession}
				<span>
					{isFind ? 'Left out in' : '· from your reply in'}
					<a class="lcb-link" href={candidate.sessionHref}>
						{candidate.sessionTitle}
					</a>
				</span>
			{:else}
				<span>{isFind ? 'Left out by a session' : '· from your reply'}</span>
			{/if}
			<span>· {day}</span>
			<span class="lcb-count">{counted}</span>
		</p>
	{/if}
	{#if open}
		<div class="lcb-body" id={bodyId} transition:disclose>
			<div class="band-body lcb-inner">
				{#if rejecting}
					<div bind:this={reasons} role="presentation" onkeydown={closeOnEscape}>
						<ReasonChoices
							label={REJECT_LABEL}
							layout="grid"
							choices={rejectReasons(isFind)}
							{chosen}
							{locked}
							saving={saving === 'reject'}
							error={refusal}
							note={REJECT_NOTE}
							bind:noteText={otherNote}
							onPick={reject}
							onNote={() => reject('other')}
						/>
					</div>
				{/if}
				{#if candidate.askText !== ''}
					<EvalQuote who="you" heading="You asked">
						<p class="lcb-quote">{candidate.askText}</p>
					</EvalQuote>
				{/if}
				{#if isFind}
					<EvalQuote who="claude" key heading="What the session found missing">
						<p class="lcb-quote">{candidate.foundMissing}</p>
					</EvalQuote>
				{:else}
					<EvalQuote
						who="you"
						key
						heading={earlier > 0 ? 'Your latest correction' : 'Your correction'}
					>
						<p class="lcb-quote">{candidate.correctingQuote}</p>
					</EvalQuote>
				{/if}
				{#if !isFind && earlier > 0}
					<p class="lcb-earlier">
						{earlier}
						{earlier === 1 ? 'earlier correction backs' : 'earlier corrections back'} this rule — see
						them on the full lesson page.
					</p>
				{/if}
				<div class="lcb-links">
					<a class="lcb-link" href={detailHref}>
						Open the full lesson<ArrowUpRight size={12} aria-hidden="true" />
					</a>
					<a class="lcb-link" href={candidate.turnHref}>
						Open the turn<ArrowUpRight size={12} aria-hidden="true" />
					</a>
				</div>
			</div>
		</div>
	{/if}
</article>

<style>
	.lcb {
		min-width: 0;
	}
	.lcb-rule {
		font-size: var(--text-md);
		font-weight: var(--weight-medium);
		color: var(--text-1);
		line-height: var(--leading-body);
		overflow-wrap: anywhere;
		text-align: left;
	}
	.lcb[data-state='approved'] .lcb-rule,
	.lcb[data-state='rejected'] .lcb-rule {
		color: var(--text-2);
	}
	.lcb-act {
		display: flex;
		flex: 0 0 auto;
		gap: var(--space-2);
		align-items: center;
		justify-content: flex-end;
		min-width: 11rem;
		padding-right: var(--space-4);
		/* the height of a size="sm" Button (h-7), held when a word replaces the buttons */
		min-height: 1.75rem;
	}
	.lcb-done {
		font-size: var(--text-xs);
		color: var(--text-3);
	}
	.lcb-done[data-state='approved'] {
		color: var(--status-success-fg);
	}
	.lcb-src {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-2);
		margin: 0;
		padding: 0 var(--space-4) var(--space-3) calc(var(--space-4) + 10px + var(--space-2));
		font-size: var(--text-sm);
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.lcb-src--refused {
		color: var(--status-danger-fg);
	}
	.lcb-count {
		margin-left: auto;
		font-size: var(--text-caption);
		color: var(--text-3);
		font-variant-numeric: tabular-nums;
	}
	.lcb-body {
		display: grid;
	}
	.lcb-inner {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-height: 0;
		overflow: hidden;
		padding-left: calc(var(--space-4) + 10px + var(--space-2));
	}
	.lcb-quote {
		margin: 0;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.lcb-earlier {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.lcb-links {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-4);
		font-size: var(--text-sm);
	}
	.lcb-link {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		color: var(--interactive-active-fg);
		text-underline-offset: var(--space-1);
	}
	.lcb-src .lcb-link {
		display: inline;
	}
	.lcb-link:hover {
		text-decoration: underline;
	}
	.lcb-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	@container (max-width: 719.98px) {
		.lcb-hd {
			flex-wrap: wrap;
		}
		.lcb-act {
			flex-basis: 100%;
			justify-content: flex-start;
			min-width: 0;
			padding: 0 var(--space-4) var(--space-2) calc(var(--space-4) + 10px + var(--space-2));
		}
		.lcb-count {
			margin-left: 0;
		}
	}
</style>
