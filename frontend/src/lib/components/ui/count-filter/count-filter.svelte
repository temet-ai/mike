<!--
@component
One choice out of a few, each with an optional icon and count. It filters what stands below it; for
switching between panels use Tabs, and for several at once use LegendFilter.
-->
<script lang="ts" module>
	import type { Component } from 'svelte';

	export interface CountFilterItem {
		value: string;
		label: string;
		count?: number;
		icon?: Component<{
			size?: number | string;
			class?: string;
			'aria-hidden'?: 'true' | boolean;
		}>;
		/** Colour of the icon, as a token: `var(--status-success-fg)`. */
		iconColor?: string;
	}
</script>

<script lang="ts">
	import type { HTMLAttributes } from 'svelte/elements';
	import { cn } from '$lib/utils';

	type CountFilterProps = Omit<HTMLAttributes<HTMLDivElement>, 'class' | 'children'> & {
		ref?: HTMLDivElement | null;
		class?: string;
		items: readonly CountFilterItem[];
		value: string;
		'aria-label': string;
		onValueChange?: (value: string) => void;
	};

	let {
		ref = $bindable(null),
		class: className,
		items,
		value = $bindable(),
		onValueChange,
		...restProps
	}: CountFilterProps = $props();

	function choose(next: string): void {
		if (next === value) return;
		value = next;
		onValueChange?.(next);
	}
</script>

<div
	bind:this={ref}
	role="group"
	data-slot="count-filter"
	class={cn('cfl', className)}
	{...restProps}
>
	{#each items as item (item.value)}
		{@const Icon = item.icon}
		<button
			type="button"
			class="cfl__item"
			data-motion="hover"
			data-value={item.value}
			data-empty={item.count === 0 ? '' : undefined}
			aria-pressed={item.value === value}
			onclick={() => choose(item.value)}
		>
			{#if Icon}
				<span class="cfl__icon" style:color={item.iconColor}>
					<Icon size={13} aria-hidden="true" />
				</span>
			{/if}
			<span>{item.label}</span>
			{#if item.count !== undefined}
				<span class="cfl__count">{item.count.toLocaleString('en-GB')}</span>
			{/if}
		</button>
	{/each}
</div>

<style>
	.cfl {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1);
		min-inline-size: 0;
	}
	.cfl__item {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		box-sizing: border-box;
		block-size: 28px;
		padding: 0 10px;
		border: var(--hairline) solid transparent;
		background: transparent;
		color: var(--text-2);
		font-family: var(--font-mono);
		font-size: var(--text-sm);
		font-variant-numeric: tabular-nums lining-nums;
		white-space: nowrap;
		cursor: pointer;
	}
	.cfl__icon {
		display: inline-flex;
		flex: none;
		inline-size: 13px;
		block-size: 13px;
	}
	.cfl__count {
		color: var(--text-1);
	}
	.cfl__item[data-empty],
	.cfl__item[data-empty] .cfl__count {
		color: var(--text-3);
	}
	.cfl__item:hover {
		background: var(--surface-2);
		color: var(--text-strong);
	}
	.cfl__item[aria-pressed='true'] {
		border-color: var(--interactive-active-border);
		background: var(--interactive-active-bg);
		color: var(--interactive-active-fg);
	}
	.cfl__item[aria-pressed='true'] .cfl__count {
		color: inherit;
	}
	.cfl__item:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
</style>
