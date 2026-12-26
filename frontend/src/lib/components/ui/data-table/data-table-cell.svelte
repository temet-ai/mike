<script lang="ts">
	import type { Snippet } from 'svelte';
	import type { HTMLTdAttributes } from 'svelte/elements';
	import { cn } from '$lib/utils';

	type DataTableCellProps = Omit<HTMLTdAttributes, 'class' | 'children' | 'align'> & {
		ref?: HTMLTableCellElement | null;
		class?: string;
		align?: 'start' | 'end';
		mono?: boolean;
		tone?: 'quiet';
		wrap?: boolean;
		colspan?: number;
		children?: Snippet;
	};

	let {
		ref = $bindable(null),
		class: className,
		align = 'start',
		mono = false,
		tone,
		wrap = true,
		colspan,
		children,
		...restProps
	}: DataTableCellProps = $props();
</script>

<td
	bind:this={ref}
	data-slot="data-table-cell"
	data-align={align}
	data-mono={mono ? '' : undefined}
	data-tone={tone}
	data-wrap={wrap ? '' : undefined}
	{colspan}
	class={cn('dt-cell', className)}
	{...restProps}
>
	{@render children?.()}
</td>

<style>
	/* A dense table sets --dt-cell-y, --dt-cell-x and, for its outer edges, --dt-edge-x. */
	.dt-cell {
		padding: var(--dt-cell-y, var(--space-2)) var(--dt-cell-x, var(--space-3));
		text-align: left;
		vertical-align: top;
		font-size: var(--text-sm);
		color: var(--text-1);
		border-bottom: var(--hairline) solid var(--border-subtle);
	}
	/* :where adds no weight, so a table that sets its own padding keeps it. */
	.dt-cell:where(:first-child) {
		padding-left: var(--dt-edge-x, var(--dt-cell-x, var(--space-3)));
	}
	.dt-cell:where(:last-child) {
		padding-right: var(--dt-edge-x, var(--dt-cell-x, var(--space-3)));
	}
	.dt-cell[data-align='end'] {
		text-align: right;
	}
	.dt-cell[data-mono] {
		font-family: var(--font-mono, monospace);
		font-variant-numeric: tabular-nums;
	}
	.dt-cell[data-tone='quiet'] {
		color: var(--text-3);
	}
	.dt-cell[data-wrap] {
		overflow-wrap: anywhere;
	}
</style>
