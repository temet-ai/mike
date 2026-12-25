<script lang="ts">
	import InlineMarkdown from '$lib/components/shared/InlineMarkdown.svelte';
	import {
		INJECTION_OUTCOMES,
		outcomeBucketTone,
		type LessonOutcomeSummary
	} from '$lib/api/memoryFeedback';

	interface Props {
		outcome: LessonOutcomeSummary;
	}

	let { outcome }: Props = $props();

	const seen = $derived(INJECTION_OUTCOMES.filter((code) => outcome.outcome_counts[code] > 0));
</script>

<article
	class="lor-row"
	data-design="funk"
	data-augmented-ui="tl-clip br-clip border"
	data-lesson-id={outcome.lesson_id}
>
	<header class="lor-head">
		<span class="lor-chip">lesson #{outcome.lesson_id}</span>
		<span class="lor-chip">injected {outcome.injection_count}×</span>
		<span class="lor-chip">
			{outcome.distinct_session_count} distinct session{outcome.distinct_session_count === 1
				? ''
				: 's'}
		</span>
	</header>

	<p class="lor-text" data-lesson-text><InlineMarkdown text={outcome.lesson_text} /></p>

	{#if seen.length > 0}
		<div
			class="lor-outcomes"
			role="group"
			aria-label="Session-judge outcomes observed after injection"
		>
			{#each seen as code (code)}
				<span class="badge-nx badge-{outcomeBucketTone(code)}">
					{code}
					{outcome.outcome_counts[code]}
				</span>
			{/each}
			{#if outcome.mean_quality_score !== null}
				<span class="lor-note">average quality {outcome.mean_quality_score.toFixed(2)}</span>
			{/if}
		</div>
	{:else}
		<p class="lor-note">No session has been judged since it was injected.</p>
	{/if}
</article>

<style>
	.lor-row {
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

	.lor-head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}

	.lor-chip {
		display: inline-flex;
		align-items: center;
		border-radius: var(--r-tol);
		background: var(--surface-2);
		color: var(--text-2);
		padding: 2px var(--space-2);
		font-size: var(--text-label);
		font-family: var(--font-mono, monospace);
	}

	.lor-text {
		margin: 0;
		white-space: pre-wrap;
		word-break: break-word;
		font-size: var(--text-xs);
		line-height: var(--leading-body);
		color: var(--text-1);
	}

	.lor-note {
		margin: 0;
		font-size: var(--text-label);
		color: var(--text-3);
	}

	.lor-outcomes {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
</style>
