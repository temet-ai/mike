<script lang="ts">
	import { Skeleton } from '$lib/components/ui/skeleton';

	/** Six rows that hold the place of a table's own while its first answer is on the way. */
	interface Props {
		columns: number;
		/** Height of a row, the same as that of the rows to come. */
		height?: number;
	}

	const { columns, height = 38 }: Props = $props();
</script>

<tbody aria-hidden="true" data-slot="skeleton-rows">
	{#each { length: 6 }, i (i)}
		<tr>
			<td colspan={columns} style:height="{height}px">
				<Skeleton style="width: {i % 2 === 0 ? 46 : 34}%" />
			</td>
		</tr>
	{/each}
</tbody>

<style>
	td {
		box-sizing: border-box;
		padding: 0 var(--space-3);
		border-bottom: var(--hairline) solid var(--border-subtle);
	}
</style>
