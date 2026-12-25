<script lang="ts">
	import type { LessonOutcomeSummary } from '$lib/api/memoryFeedback';
	import LessonOutcomeRow from './LessonOutcomeRow.svelte';
	import MemorySection from './MemorySection.svelte';
	import { OUTCOMES_PER_PAGE, pageCountOf } from './listPages';

	interface Props {
		outcomes: LessonOutcomeSummary[];
	}

	let { outcomes }: Props = $props();

	let picked = $state(1);
	const page = $derived(Math.min(picked, pageCountOf(outcomes.length, OUTCOMES_PER_PAGE)));
	const shown = $derived(outcomes.slice((page - 1) * OUTCOMES_PER_PAGE, page * OUTCOMES_PER_PAGE));
</script>

<MemorySection
	title="Outcomes"
	noun="outcome"
	total={outcomes.length}
	{page}
	perPage={OUTCOMES_PER_PAGE}
	onPage={(next) => {
		picked = next;
	}}
>
	<p class="ocs-caveat">
		What happened in sessions <em>after</em> each lesson was injected — not proof the lesson caused it.
		A lesson injected into a session that later succeeded is a correlation, not evidence of that outcome.
	</p>

	{#if outcomes.length === 0}
		<p class="ocs-empty">No lesson has been injected into a request yet.</p>
	{:else}
		<ul class="ocs-list" role="list">
			{#each shown as outcome (outcome.lesson_id)}
				<li><LessonOutcomeRow {outcome} /></li>
			{/each}
		</ul>
	{/if}
</MemorySection>

<style>
	.ocs-caveat {
		margin: 0;
		font-size: var(--text-xs);
		line-height: var(--leading-body);
		color: var(--text-2);
		font-style: italic;
	}

	.ocs-empty {
		margin: 0;
		font-size: var(--text-sm);
		font-style: italic;
		color: var(--text-2);
	}

	.ocs-list {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
</style>
