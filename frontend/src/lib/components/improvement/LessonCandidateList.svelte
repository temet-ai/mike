<!--
@component
The Lessons panel: one frame holding a lead line that says what Approve and Reject do, then the
lessons grouped by project (alphabetical, "No project" last) and by the conversation each came
from, newest first. A decided lesson stays in its place; `decided` says how each was decided.
-->
<script lang="ts">
	import { SvelteSet } from 'svelte/reactivity';
	import type { ResolvedPathname } from '$app/types';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import PartPlaceholder from './PartPlaceholder.svelte';
	import LessonCandidateCard from './LessonCandidateCard.svelte';
	import ProjectConversationGroups from './ProjectConversationGroups.svelte';
	import type { LessonCandidate, RejectReason } from '$lib/api/improvement';

	interface Props {
		candidates: LessonCandidate[];
		loading?: boolean;
		loadingLabel?: string;
		error: string | null;
		decided?: ReadonlyMap<number, 'approved' | 'rejected'>;
		detailHrefFor: (id: number) => ResolvedPathname;
		onApprove: (id: number) => Promise<void>;
		onReject: (id: number, reason: RejectReason, note?: string) => Promise<void>;
		onRetry: () => void;
	}

	const {
		candidates,
		loading = false,
		loadingLabel = 'Loading lessons…',
		error,
		decided = new Map(),
		detailHrefFor,
		onApprove,
		onReject,
		onRetry
	}: Props = $props();

	const newestFirst = $derived(
		[...candidates].sort((a, b) => b.createdAt.localeCompare(a.createdAt))
	);

	// One lesson is often answered before the one above it is saved.
	const saving = new SvelteSet<number>();
	let announcement = $state('');

	async function answer(
		id: number,
		as: 'approved' | 'rejected',
		send: () => Promise<void>
	): Promise<void> {
		saving.add(id);
		announcement = '';
		try {
			await send();
			announcement = `Lesson ${id} ${decided.get(id) ?? as}.`;
		} finally {
			saving.delete(id);
		}
	}
</script>

<section
	class="lcl edge mech-group"
	aria-label="Lessons waiting on you"
	data-slot="lesson-candidate-list"
>
	<div class="band-body lcl-lead" data-testid="lesson-action-effect">
		Approve sends a rule to later sessions of its project, starting with their next message. Reject
		keeps it from ever being sent, and the reason you pick is kept as feedback.
		<span class="sr-only" role="status">{announcement}</span>
	</div>
	{#if error}
		<div class="band-body pt-3">
			<LoadErrorBanner title="Could not load the lessons." detail={error} {onRetry} />
		</div>
	{:else if loading}
		<div class="band-body pt-3"><PartPlaceholder label={loadingLabel} /></div>
	{:else if candidates.length === 0}
		<div class="band-body lcl-empty">No lessons are waiting on you.</div>
	{:else}
		<ProjectConversationGroups items={newestFirst} key={(c) => c.id} one="lesson" many="lessons">
			{#snippet item(candidate)}
				<LessonCandidateCard
					{candidate}
					showSession={false}
					detailHref={detailHrefFor(candidate.id)}
					decision={decided.get(candidate.id) ?? 'waiting'}
					busy={saving.has(candidate.id)}
					onApprove={() => answer(candidate.id, 'approved', () => onApprove(candidate.id))}
					onReject={(reason, note) =>
						answer(candidate.id, 'rejected', () => onReject(candidate.id, reason, note))}
				/>
			{/snippet}
		</ProjectConversationGroups>
	{/if}
</section>

<style>
	.lcl {
		--edge: var(--edge-sm);
		min-width: 0;
	}
	.lcl-lead,
	.lcl-empty {
		padding-top: var(--space-3);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
</style>
