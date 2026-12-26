<script lang="ts">
	import type { HeldComparison, HeldSide } from '$lib/api/decisions';
	import {
		DataTable,
		DataTableCell,
		DataTableGroupRow,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { formatCount, formatPoints, formatProbability, NO_VALUE } from '$lib/decisions/format';
	import { FEWEST_SESSIONS, heldGroups, isTooFew, sessionsSoFar } from '$lib/decisions/held';
	import { heldFindingWords } from '$lib/decisions/words';

	interface Props {
		comparisons: HeldComparison[];
	}

	const { comparisons }: Props = $props();

	const COLUMNS: DataTableColumn[] = [
		{ key: 'what', label: 'What was seen' },
		{ key: 'sent', label: 'When sent', width: '170px' },
		{ key: 'kept', label: 'When kept back', width: '170px' },
		{ key: 'difference', label: 'Difference', width: '270px' }
	];
	const groups = $derived(heldGroups(comparisons));
	const count = (value: number | undefined) =>
		value === undefined ? NO_VALUE : formatCount(value);
	const scopeWord = (scope: string) => scope.charAt(0).toUpperCase() + scope.slice(1);
</script>

{#snippet side(of: HeldSide | undefined, tooFew: boolean)}
	{#if of === undefined}
		{NO_VALUE}
	{:else}
		{#if tooFew || typeof of.rate !== 'number'}
			{count(of.yes)} did
		{:else}
			{formatProbability(of.rate)}
		{/if}
		<div class="under">{count(of.measured)} of {count(of.assigned)} seen</div>
	{/if}
{/snippet}

{#if groups.length === 0}
	<p class="quiet">No held lesson has been sent yet.</p>
{:else}
	<DataTable label="Held lessons that were sent anyway" columns={COLUMNS}>
		{#each groups as group (group.scope)}
			<tbody>
				{#if group.scope !== 'all'}
					<DataTableGroupRow colspan={COLUMNS.length} label={scopeWord(group.scope)} />
				{/if}
				{#each group.rows as row (row.measure)}
					{@const tooFew = isTooFew(row)}
					<DataTableRow>
						<DataTableCell>{row.meaning ?? row.measure}</DataTableCell>
						<DataTableCell>{@render side(row.sent, tooFew)}</DataTableCell>
						<DataTableCell>{@render side(row.kept_back, tooFew)}</DataTableCell>
						<DataTableCell>
							{#if tooFew}
								<span class="quiet">
									Too few sessions yet ({sessionsSoFar(row)} of {FEWEST_SESSIONS})
								</span>
							{:else}
								{heldFindingWords(row.finding ?? '')}
								{#if typeof row.difference === 'number'}
									<div class="under">
										{formatPoints(row.difference)} points{typeof row.low === 'number' &&
										typeof row.high === 'number'
											? `, 95% interval ${formatPoints(row.low)} to ${formatPoints(row.high)}`
											: ''}
									</div>
								{/if}
								{#if row.uneven_loss}
									<div class="under">one side has more outcomes that were not seen</div>
								{/if}
							{/if}
						</DataTableCell>
					</DataTableRow>
				{/each}
			</tbody>
		{/each}
	</DataTable>
{/if}

<style>
	.quiet {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.under {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
</style>
