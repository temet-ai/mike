<script lang="ts">
	import type { HTMLThAttributes } from 'svelte/elements';
	import { cn } from '$lib/utils';

	type DataTableGroupRowProps = Omit<HTMLThAttributes, 'class' | 'children' | 'colspan'> & {
		ref?: HTMLTableCellElement | null;
		class?: string;
		colspan: number;
		label: string;
		/** A quiet word after the label, such as how many rows follow. */
		note?: string;
	};

	let {
		ref = $bindable(null),
		class: className,
		colspan,
		label,
		note,
		...restProps
	}: DataTableGroupRowProps = $props();
</script>

<tr data-slot="data-table-group-row">
	<th
		bind:this={ref}
		scope="rowgroup"
		{colspan}
		data-noted={note === undefined ? undefined : ''}
		class={cn('panel-subhd dt-group', className)}
		{...restProps}
	>
		{label}{#if note !== undefined}<span class="dt-group__note">{note}</span>{/if}
	</th>
</tr>

<style>
	.dt-group {
		padding: var(--space-3) var(--dt-edge-x, var(--space-3)) var(--space-2);
		text-align: left;
		border-bottom: var(--hairline) solid var(--border-subtle);
	}
	.dt-group[data-noted] {
		padding: 14px var(--dt-edge-x, var(--space-3)) 6px;
		color: var(--text-1);
		font-size: var(--text-xs);
	}
	.dt-group__note {
		margin-left: var(--space-2);
		color: var(--text-3);
		font-family: var(--font-mono);
		letter-spacing: normal;
		text-transform: none;
	}
</style>
