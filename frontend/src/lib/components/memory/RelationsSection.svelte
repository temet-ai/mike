<script lang="ts">
	import LessonRelationCard from './LessonRelationCard.svelte';
	import MemorySection from './MemorySection.svelte';
	import { RELATIONS_PER_PAGE } from './listPages';
	import type { LessonRelation, RightKind } from '$lib/api/memoryFeedback';

	interface Props {
		/** The relations of the page shown. */
		relations: LessonRelation[];
		total: number;
		page?: number;
		onPage?: (page: number) => void | Promise<void>;
		onConfirm?: (relation: LessonRelation) => void;
		onReject?: (relation: LessonRelation, rightKind?: RightKind) => void;
		/** The relations whose answer is being saved. */
		deciding?: ReadonlySet<number>;
		/** What each answer given on this visit did. */
		results?: ReadonlyMap<number, string>;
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
		deciding = new Set(),
		results = new Map(),
		decisionAnnouncement = '',
		decideErrors = {}
	}: Props = $props();
</script>

<MemorySection
	title="Relationships"
	hint="Lessons mike found to be related. When you confirm that one adds to another, says the same or says the opposite, that is only recorded."
	{total}
	{page}
	perPage={RELATIONS_PER_PAGE}
	{onPage}
>
	<span class="sr-only" role="status" aria-live="polite">{decisionAnnouncement}</span>
	{#if relations.length === 0}
		<p class="rls-empty">No lesson relationships have been proposed yet.</p>
	{:else}
		<p class="rls-lead">
			Confirming that a lesson replaces another stops sessions getting the replaced one. Rejecting
			only drops the relation, whatever reason you give, and no answer can be taken back.
		</p>
		<ul class="rls-list" role="list">
			{#each relations as relation (relation.id)}
				<li>
					<LessonRelationCard
						{relation}
						{onConfirm}
						{onReject}
						deciding={deciding.has(relation.id)}
						result={results.get(relation.id) ?? null}
						decideError={decideErrors[relation.id] ?? null}
					/>
				</li>
			{/each}
		</ul>
	{/if}
</MemorySection>

<style>
	.rls-lead {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-2);
	}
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
