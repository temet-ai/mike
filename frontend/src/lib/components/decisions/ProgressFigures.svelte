<script lang="ts">
	import type { Fit, SelectedModel } from '$lib/api/decisions';
	import { formatMoment } from '$lib/decisions/format';
	import { rowKey } from '$lib/decisions/learning';
	import {
		comparison,
		fitsSince,
		isLessonFit,
		laterFate,
		newerPreview,
		resultOf,
		shareWords,
		type ProgressQuestion
	} from '$lib/decisions/progress';
	import { axisWord } from '$lib/decisions/words';
	import ProgressResult from './ProgressResult.svelte';

	/** A question and one of its fits: what mike had right before it and after it, the result and when. */
	interface Props {
		question: ProgressQuestion;
		fit: Fit;
		now?: number;
		selected?: SelectedModel[];
		onOpenFit: (key: string) => void;
	}

	const { question, fit, now = Date.now(), selected, onOpenFit }: Props = $props();

	/** From this many fits the chart no longer shows them all at once. */
	const SCROLLS_FROM = 15;

	const grouped = $derived(question.group === 'few');
	const preview = $derived(resultOf(fit) === 'preview');
	const both = $derived(preview ? null : comparison(fit));
	const later = $derived(laterFate(fit, selected));
	const newer = $derived(newerPreview(question.fits, fit));
	const since = $derived(question.fits.length >= (grouped ? 2 : SCROLLS_FROM));
</script>

<div class="figures" data-slot="progress-figures">
	<p class="figures__name">{axisWord(question.axis)}</p>
	{#if question.variant}<p class="quiet">{question.variant}</p>{/if}
	{#if both !== null}
		<dl class="figures__pair">
			{#each [['Before', both.before], ['After', both.after]] as const as [word, share] (word)}
				{@const said = shareWords(share)}
				<div data-share={word}>
					<dt>{word}</dt>
					<dd>
						<span class="figures__share">{said.main}</span>
						{#if said.cases !== null}<span class="figures__cases">{said.cases}</span>{/if}
					</dd>
				</div>
			{/each}
		</dl>
	{:else if !preview && !isLessonFit(fit)}
		<p class="figures__none">No figure for the point</p>
	{/if}
	<div class="figures__when" data-after={both === null ? undefined : ''}>
		{#if !grouped}<ProgressResult {fit} />{/if}
		{#if later !== null}<p class="quiet">{later}</p>{/if}
		<button type="button" onclick={() => onOpenFit(rowKey(fit))}>{formatMoment(fit.at)}</button>
		{#if newer !== null}<p class="quiet">{newer}</p>{/if}
		{#if since}<p class="quiet">{fitsSince(question.fits, now)}</p>{/if}
	</div>
</div>

<style>
	.figures {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.figures__name {
		margin: 0;
		color: var(--text-strong);
		font: inherit;
		font-size: var(--text-md);
		line-height: 18px;
	}
	.quiet {
		color: var(--text-3);
		font-size: var(--text-xs);
		line-height: 16px;
	}
	.figures__pair {
		display: flex;
		gap: var(--space-5);
		margin: 10px 0 0;
		color: var(--text-3);
		font-size: var(--text-xs);
		line-height: 16px;
	}
	.figures__pair dd {
		margin: 0;
	}
	.figures__pair span {
		display: block;
		font-variant-numeric: lining-nums;
		white-space: nowrap;
	}
	.figures__share {
		color: var(--text-1);
		font: var(--weight-display) var(--text-xl) / var(--leading-tight) var(--font-display);
	}
	[data-share='Before'] .figures__share {
		color: var(--text-2);
	}
	.figures__none {
		margin-top: 10px;
		color: var(--text-2);
		font-size: var(--text-sm);
		line-height: 18px;
	}
	.figures__when {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		margin-top: var(--space-2);
		line-height: 18px;
	}
	button {
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--interactive-active-fg);
		font: inherit;
		font-size: var(--text-xs);
		line-height: 18px;
		font-variant-numeric: tabular-nums lining-nums;
		cursor: pointer;
	}
	button:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	button:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
</style>
