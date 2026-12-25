<!--
@component
One standing-directive proposal: an instruction the operator had to give more than once, or a
step he confirmed was already authorised. Approve (with the text editable first) turns it into
a lesson that reaches later sessions the same way a judge-sourced lesson does; Reject archives
it with an optional note. It has no frame of its own: `DirectiveProposalsSection` gives it one,
and the line and the room between two proposals.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { Button } from '$lib/components/ui/button';
	import * as Field from '$lib/components/ui/field';
	import {
		approveProposal,
		getProposal,
		rejectProposal,
		sourceLabel
	} from '$lib/api/directiveProposals';
	import type { DirectiveProposal, ProposalDetail } from '$lib/api/directiveProposals';
	import { formatDate } from '$lib/components/eval/evalReview';
	import AcceptChance from '$lib/components/shared/AcceptChance.svelte';

	let {
		proposal,
		onDecided,
		chance = null,
		showChance = false
	}: {
		proposal: DirectiveProposal;
		onDecided?: () => void;
		chance?: number | null;
		showChance?: boolean;
	} = $props();

	const evidenceWindow = $derived.by(() => {
		const first = formatDate(proposal.first_evidence_at);
		const last = formatDate(proposal.last_evidence_at);
		if (!first || !last) return '';
		return first === last ? ` on ${first}` : ` from ${first} to ${last}`;
	});

	let detail = $state<ProposalDetail | null>(null);
	let note = $state('');
	let approving = $state(false);
	let approveText = $state(untrack(() => proposal.proposed_text));
	let busy = $state(false);
	let rowError = $state<string | null>(null);

	async function toggleEvidence(): Promise<void> {
		if (detail) {
			detail = null;
			return;
		}
		try {
			detail = await getProposal(proposal.id);
		} catch (e) {
			rowError = e instanceof Error ? e.message : String(e);
		}
	}

	function startApprove(): void {
		approveText = proposal.proposed_text;
		approving = true;
	}

	function cancelApprove(): void {
		approving = false;
	}

	async function confirmApprove(): Promise<void> {
		busy = true;
		rowError = null;
		try {
			await approveProposal(proposal.id, {
				text: approveText,
				kind: proposal.proposed_kind,
				target_project_ids: proposal.project_id !== null ? [proposal.project_id] : []
			});
			onDecided?.();
		} catch (e) {
			rowError = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}

	async function reject(): Promise<void> {
		busy = true;
		try {
			await rejectProposal(proposal.id, note);
			rowError = null;
			onDecided?.();
		} catch (e) {
			rowError = e instanceof Error ? e.message : String(e);
		} finally {
			busy = false;
		}
	}
</script>

<article class="dpc" data-proposal-id={proposal.id} aria-label="Standing directive proposal">
	<div class="dpc-body">
		<div class="dpc-meta-row">
			<p class="dpc-meta">
				<span class="machine">{sourceLabel(proposal.source)}</span> — {proposal.evidence_count} times
				in
				{proposal.session_count} sessions{evidenceWindow}
			</p>
			<AcceptChance {chance} show={showChance} />
		</div>
		<p class="dpc-text" data-proposal-text>{proposal.proposed_text}</p>

		<Button
			variant="outline"
			size="sm"
			class="self-start aria-expanded:bg-[var(--interactive-active-bg)] aria-expanded:text-[var(--interactive-active-fg)]"
			aria-expanded={detail !== null}
			onclick={() => void toggleEvidence()}
		>
			Every piece of evidence
		</Button>
		{#if detail}
			<ol class="dpc-evidence">
				{#each detail.evidence as ev (ev.kind + ev.ref_id)}
					<li class="dpc-evidence-item" data-evidence-ref={ev.ref_id}>
						{ev.gone ? `${ev.kind} ${ev.ref_id} is gone` : (ev.message_text ?? '')}
					</li>
				{/each}
			</ol>
		{/if}

		{#if approving}
			<div class="dpc-approve">
				<label class="dpc-approve-label" for={`dpc-approve-${proposal.id}`}>
					Approve this as a lesson (edit the text if you want):
				</label>
				<Field.Root
					id={`dpc-approve-${proposal.id}`}
					class="dpc-approve-text"
					multiline
					bind:value={approveText}
				/>
				<div class="dpc-actions">
					<Button disabled={busy} onclick={() => void confirmApprove()}>
						{busy ? 'Saving' : 'Confirm approve'}
					</Button>
					<Button variant="outline" disabled={busy} onclick={cancelApprove}>Cancel</Button>
				</div>
			</div>
		{:else}
			<div class="dpc-actions">
				<Button onclick={startApprove}>Approve</Button>
				<Field.Root
					class="dpc-note"
					placeholder="Why not (optional)"
					aria-label="Why not (optional)"
					bind:value={note}
				/>
				<Button variant="outline" disabled={busy} onclick={() => void reject()}>Reject</Button>
			</div>
		{/if}

		{#if rowError}
			<p class="dpc-error" role="alert">{rowError}</p>
		{/if}
	</div>
</article>

<style>
	.dpc {
		min-width: 0;
	}
	.dpc-meta-row {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-3);
	}
	.dpc-meta {
		margin: 0;
		font-size: var(--text-xs);
		color: var(--text-3);
	}
	.dpc-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.dpc-text {
		margin: 0;
		font-family: var(--font-display);
		font-size: var(--text-lg);
		font-weight: var(--weight-display);
		color: var(--text-1);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.dpc-evidence {
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.dpc-evidence-item {
		padding-top: var(--space-3);
		border-top: var(--hairline) solid var(--border-subtle);
		list-style: none;
		font-size: var(--text-xs);
		color: var(--text-2);
		white-space: pre-wrap;
	}
	.dpc-approve {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.dpc-approve-label {
		font-size: var(--text-xs);
		color: var(--text-2);
	}
	/* As tall as its text, from three lines to about a third of the window, and it scrolls beyond that. */
	.dpc-approve :global(.dpc-approve-text textarea) {
		field-sizing: content;
		min-block-size: calc(3lh + 2 * var(--space-2));
		max-block-size: 20rem;
	}
	.dpc-actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.dpc-actions :global(.dpc-note) {
		flex: 1 1 14rem;
	}
	.dpc-error {
		margin: 0;
		font-size: var(--text-xs);
		color: var(--status-danger-fg);
	}
</style>
