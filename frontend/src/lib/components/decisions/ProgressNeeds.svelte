<script lang="ts">
	import { CircleCheck } from '@lucide/svelte';
	import type { Requirement } from '$lib/api/decisions';
	import { ShareBar } from '$lib/components/ui/share-bar';
	import { isMet } from '$lib/decisions/learning';
	import { shortestTerms, termWords } from '$lib/decisions/progress';
	import { phaseWord } from '$lib/decisions/words';

	/** How much a question has of what a fit needs, a bar for each part of it. */
	interface Props {
		needs: Requirement[];
		/** Whether a fit has run. A count it kept no note of is then missing for good. */
		fitted: boolean;
		/** Under each other, or three beside each other over the full width. */
		layout: 'stack' | 'row';
		/** Opens the fit that has them all. Without it every part is shown here. */
		onMore?: () => void;
	}

	const { needs, fitted, layout, onMore }: Props = $props();

	const terms = $derived(shortestTerms(needs, onMore ? 3 : needs.length));
	const isKnown = ({ have }: Requirement) => typeof have === 'number';
</script>

<div class="needs" data-slot="progress-needs">
	<ul class="needs__terms" data-layout={layout}>
		{#each terms.shown as need, i (i)}
			{@const met = isKnown(need) && isMet(need)}
			<li>
				<p class="needs__line">
					<span>{phaseWord(need.phase)}</span>
					<span class="needs__count" data-known={isKnown(need) ? '' : undefined}>
						{#if met}
							<CircleCheck size={12} aria-hidden="true" />
							<span class="sr-only">met</span>
						{/if}
						{termWords(need, fitted)}
					</span>
				</p>
				{#if typeof need.have !== 'number'}
					<span class="needs__unknown"></span>
				{:else if typeof need.want === 'number'}
					<ShareBar
						class="needs__bar"
						size="thin"
						max={need.want}
						segments={[{ value: need.have, tone: 'info' }]}
					/>
				{/if}
				<p class="needs__what">{need.what}</p>
			</li>
		{/each}
	</ul>
	{#if onMore && terms.more > 0}
		<button type="button" class="needs__more" onclick={onMore}>{terms.more} more in the fit</button>
	{/if}
</div>

<style>
	.needs__terms {
		display: grid;
		gap: 10px var(--space-5);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.needs__terms[data-layout='row'] {
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 14px 20px;
	}
	.needs__line {
		display: flex;
		justify-content: space-between;
		gap: var(--space-3);
		color: var(--text-1);
		font-size: var(--text-sm);
		line-height: 16px;
	}
	.needs__count {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		color: var(--text-3);
		font-variant-numeric: tabular-nums lining-nums;
		white-space: nowrap;
	}
	.needs__count[data-known] {
		color: var(--text-1);
	}
	.needs__count :global(svg) {
		color: var(--text-3);
	}
	.needs :global(.needs__bar) {
		margin-block: var(--space-1);
	}
	.needs__unknown {
		display: block;
		height: 1px;
		margin-block: 6px 7px;
		border-top: var(--hairline) dashed var(--border-strong);
	}
	.needs__what {
		color: var(--text-3);
		font-size: var(--text-xs);
		line-height: 14px;
	}
	.needs__more {
		margin-top: 10px;
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--interactive-active-fg);
		font: inherit;
		font-size: var(--text-xs);
		cursor: pointer;
	}
	.needs__more:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.needs__more:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
</style>
