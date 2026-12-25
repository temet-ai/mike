<script lang="ts">
	import type { HTMLAttributes } from 'svelte/elements';
	import { cn } from '$lib/utils';
	import { rateTier, wholePercent } from './rate';

	interface Props extends Omit<HTMLAttributes<HTMLSpanElement>, 'title' | 'children'> {
		class?: string;
		right: number;
		total: number;
		/** Whether anything was asked: with no labels, an empty track shows only then. */
		asked: boolean;
		/** The cell in words, for the native tooltip and for screen readers. */
		title: string;
	}

	let { class: className, right, total, asked, title, ...restProps }: Props = $props();

	const tier = $derived(rateTier(total));
	const percent = $derived(wholePercent(right, total));
</script>

<span class={cn('rate', className)} data-slot="rate-cell" data-tier={tier} {title} {...restProps}>
	<span class="sr-only">{title}</span>
	{#if tier === 'few'}
		<span class="rate__value" aria-hidden="true">{right}/{total}</span>
	{:else if tier !== 'none'}
		<span class="rate__value" aria-hidden="true">{percent}%</span>
		<span class="rate__total" aria-hidden="true">{total.toLocaleString('en-GB')}</span>
	{/if}
	{#if tier !== 'none' || asked}
		<span class="rate__track" aria-hidden="true">
			<span class="rate__fill" style:width="{percent}%"></span>
		</span>
	{/if}
</span>

<style>
	/* A dimmed table or row sets --rate-cell-text and --rate-cell-fill on an ancestor. */
	.rate {
		position: relative;
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-1);
		box-sizing: border-box;
		min-width: 0;
		min-height: var(--control-h);
		padding-inline: var(--space-2);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}
	.rate__value,
	.rate__total {
		color: var(--text-3);
	}
	.rate[data-tier='some'] .rate__value {
		color: var(--rate-cell-text, var(--text-2));
	}
	.rate[data-tier='enough'] .rate__value {
		color: var(--rate-cell-text, var(--text-1));
		font-weight: var(--weight-medium);
	}
	.rate__track {
		position: absolute;
		inset: auto var(--space-2) 5px;
		height: 2px;
		background: var(--border-subtle);
	}
	.rate__fill {
		display: block;
		height: 100%;
		background: var(--border-strong);
	}
	.rate[data-tier='enough'] .rate__fill {
		background: var(--rate-cell-fill, var(--data-teal-fg));
	}
</style>
