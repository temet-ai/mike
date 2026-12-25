<script lang="ts">
	import LessonRelationCard from './LessonRelationCard.svelte';
	import MemorySection from './MemorySection.svelte';
	import { RELATIONS_PER_PAGE } from './listPages';
	import type { LessonRelation } from '$lib/api/memoryFeedback';

	interface Props {
		/** The relations of the page shown. */
		relations: LessonRelation[];
		total: number;
		page?: number;
		onPage?: (page: number) => void | Promise<void>;
		onConfirm?: (relation: LessonRelation) => void;
		onReject?: (relation: LessonRelation) => void;
		decidingId?: number | null;
		decideErrors?: Record<number, string>;
		decisionAnnouncement?: string;
	}

	let {
		relations,
		total,
		page = 1,
		onPage,
		onConfirm,
		onReject,
		decidingId = null,
		decisionAnnouncement = '',
		decideErrors = {}
	}: Props = $props();
</script>

<MemorySection
	title="Relationships"
	hint="Lessons the consolidation pass has flagged as related to one another — one superseding, refining, recurring with, or contradicting another. Confirming or rejecting a relation never deletes a lesson; it only records the judgment."
	noun="relation"
	{total}
	{page}
	perPage={RELATIONS_PER_PAGE}
	{onPage}
>
	<span class="sr-only" role="status" aria-live="polite">{decisionAnnouncement}</span>
	{#if relations.length === 0}
		<p class="rls-empty">No lesson relationships have been proposed yet.</p>
	{:else}
		<ul class="rls-list" role="list">
			{#each relations as relation (relation.id)}
				<li>
					<LessonRelationCard
						{relation}
						{onConfirm}
						{onReject}
						deciding={decidingId === relation.id}
						decideError={decideErrors[relation.id] ?? null}
					/>
				</li>
			{/each}
		</ul>
	{/if}
</MemorySection>

<style>
	.rls-empty {
		margin: 0;
		font-size: var(--text-sm);
		font-style: italic;
		color: var(--text-2);
	}

	.rls-list {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
</style>
