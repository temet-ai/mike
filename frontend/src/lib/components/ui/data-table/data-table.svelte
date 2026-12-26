<script lang="ts" module>
	export interface DataTableColumn {
		key: string;
		label: string;
		align?: 'start' | 'end';
		tooltip?: string;
		/** A CSS width. One is enough to fix the layout; columns without one share what is left. */
		width?: string;
		/** The head sorts the table through `onSort`. */
		sortable?: boolean;
	}

	export interface DataTableSort {
		key: string;
		dir: 'asc' | 'desc';
	}
</script>

<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { HTMLAttributes } from 'svelte/elements';
	import { ArrowDown, ArrowUp, Info } from '@lucide/svelte';
	import { cn } from '$lib/utils';
	import * as TooltipUI from '$lib/components/ui/tooltip';

	type DataTableProps = Omit<HTMLAttributes<HTMLDivElement>, 'class' | 'children'> & {
		ref?: HTMLDivElement | null;
		class?: string;
		label: string;
		columns: DataTableColumn[];
		sort?: DataTableSort | null;
		onSort?: (key: string) => void;
		/** Keeps the head this far from the top of the window while the page scrolls. */
		stickyTop?: string;
		children?: Snippet;
	};

	let {
		ref = $bindable(null),
		class: className,
		label,
		columns,
		sort = null,
		onSort,
		stickyTop,
		children,
		...restProps
	}: DataTableProps = $props();

	const fixed = $derived(columns.some((column) => column.width !== undefined));

	function sortedAs(column: DataTableColumn): 'ascending' | 'descending' | 'none' | undefined {
		if (!column.sortable) return undefined;
		if (sort?.key !== column.key) return 'none';
		return sort.dir === 'asc' ? 'ascending' : 'descending';
	}
</script>

{#snippet help(tooltip: string)}<TooltipUI.Root>
		<TooltipUI.Trigger class="dt-help" aria-label={tooltip}>
			<Info size={11} aria-hidden="true" />
		</TooltipUI.Trigger>
		<TooltipUI.Content side="top">{tooltip}</TooltipUI.Content>
	</TooltipUI.Root>{/snippet}

<div
	bind:this={ref}
	data-slot="data-table"
	data-sticky={stickyTop === undefined ? undefined : ''}
	style:--dt-sticky-top={stickyTop}
	class={cn('dt-scroll', className)}
	{...restProps}
>
	<table class="dt" data-fixed={fixed ? '' : undefined} aria-label={label}>
		{#if fixed}
			<colgroup>
				{#each columns as column (column.key)}
					<col style:width={column.width} />
				{/each}
			</colgroup>
		{/if}
		<thead>
			<tr>
				{#each columns as column (column.key)}
					<th
						class="panel-subhd"
						scope="col"
						data-align={column.align ?? 'start'}
						aria-sort={sortedAs(column)}
					>
						<span class="dt-th">
							{#if column.sortable}
								<span class="dt-sorter">
									<span class="dt-arrow">
										{#if sort?.key === column.key}
											{#if sort.dir === 'asc'}
												<ArrowUp size={11} aria-hidden="true" />
											{:else}
												<ArrowDown size={11} aria-hidden="true" />
											{/if}
										{/if}
									</span>
									<button type="button" class="dt-sort" onclick={() => onSort?.(column.key)}>
										{column.label}
									</button>
									{#if column.tooltip}{@render help(column.tooltip)}{/if}
								</span>
							{:else if column.tooltip}
								{@const words = column.label.split(/ (?=[^ ]*$)/)}
								{words.length > 1 ? `${words[0]} ` : ''}<span class="dt-tail">
									{words[words.length - 1]}{@render help(column.tooltip)}
								</span>
							{:else}
								{column.label}
							{/if}
						</span>
					</th>
				{/each}
			</tr>
		</thead>
		{@render children?.()}
	</table>
</div>

<style>
	.dt-scroll {
		overflow-x: auto;
	}
	/* A scroll box would catch the sticking, so a table with a sticky head has none. */
	.dt-scroll[data-sticky] {
		overflow-x: visible;
	}
	.dt {
		width: 100%;
		border-collapse: collapse;
	}
	.dt[data-fixed] {
		table-layout: fixed;
	}
	.dt-scroll[data-sticky] > .dt > thead th {
		position: sticky;
		top: var(--dt-sticky-top);
		z-index: 2;
		background: var(--surface-2);
		/* A collapsed border stays behind when the cell sticks. */
		box-shadow: inset 0 calc(-1 * var(--hairline)) var(--border-subtle);
	}
	.dt th {
		padding: var(--space-2) var(--dt-cell-x, var(--space-3));
		text-align: left;
		vertical-align: bottom;
		font-variant-numeric: lining-nums;
		border-bottom: var(--hairline) solid var(--border-subtle);
	}
	.dt th[data-align='end'] {
		text-align: right;
	}
	/* :where adds no weight, so a table that sets its own padding keeps it. */
	.dt th:where(:first-child) {
		padding-left: var(--dt-edge-x, var(--dt-cell-x, var(--space-3)));
	}
	.dt th:where(:last-child) {
		padding-right: var(--dt-edge-x, var(--dt-cell-x, var(--space-3)));
	}
	.dt-th {
		display: inline-block;
		white-space: nowrap;
	}
	.dt[data-fixed] .dt-th {
		white-space: normal;
	}
	.dt-sorter {
		position: relative;
		display: inline-flex;
		align-items: last baseline;
	}
	/* A flex item ignores vertical-align; this is the same 1px as in a plain head. */
	.dt-sorter :global(.dt-help) {
		top: 1px;
	}
	.dt-sort {
		padding: 0;
		border: 0;
		background: transparent;
		color: inherit;
		font: inherit;
		letter-spacing: inherit;
		text-align: inherit;
		text-transform: inherit;
		cursor: pointer;
	}
	.dt-sort:hover,
	.dt th[aria-sort='ascending'] .dt-sort,
	.dt th[aria-sort='descending'] .dt-sort {
		color: var(--text-strong);
	}
	.dt-sort:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	/* The arrow stands in the space before the head, so sorting moves no word. */
	.dt-arrow {
		position: absolute;
		right: 100%;
		bottom: 2px;
		display: inline-flex;
		margin-right: 2px;
		color: var(--interactive-active-fg);
	}
	/* The icon stays in the text flow after the last word, so a wrapped header never strands it. */
	.dt-tail {
		white-space: nowrap;
	}
	.dt-th :global(.dt-help) {
		position: relative;
		display: inline-flex;
		margin-left: var(--space-1);
		vertical-align: -1px;
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--text-3);
		cursor: inherit;
	}
	/* A 32px hit area around the 11px icon. */
	.dt-th :global(.dt-help)::after {
		content: '';
		position: absolute;
		inset: -11px;
	}
	.dt-th :global(.dt-help:focus-visible) {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
</style>
