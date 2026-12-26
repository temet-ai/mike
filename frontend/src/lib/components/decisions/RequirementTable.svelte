<script lang="ts">
	import { CircleCheck, CircleDashed } from '@lucide/svelte';
	import type { Requirement } from '$lib/api/decisions';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import { formatCount } from '$lib/decisions/format';
	import { byPhase, isMet } from '$lib/decisions/learning';
	import { phaseWord, proofWords } from '$lib/decisions/words';

	/** What one fit was measured by, part by part: how much there was and how much it takes. */
	interface Props {
		needs: Requirement[];
		label: string;
	}

	const { needs, label }: Props = $props();

	/** Only a model for lessons is tested part by part. */
	const tested = $derived(needs.some((need) => need.proof));
	const columns = $derived<DataTableColumn[]>([
		{ key: 'phase', label: 'For', width: '130px' },
		{ key: 'what', label: 'What it counts' },
		{ key: 'have', label: 'Have', width: '190px' },
		...(tested ? [{ key: 'proof', label: 'What the test found', width: '260px' }] : [])
	]);
	const rows = $derived(byPhase(needs));

	const isKnown = ({ have }: Requirement) => typeof have === 'number';
	function countOf(need: Requirement): string {
		const { have, want } = need;
		if (have === null || have === undefined) return 'not recorded';
		return want === null || want === undefined
			? formatCount(have)
			: `${formatCount(have)} of ${formatCount(want)}`;
	}
</script>

<DataTable {label} {columns}>
	<tbody>
		{#each rows as need, i (i)}
			{@const met = isMet(need)}
			<DataTableRow class="need" data-met={met ? '' : undefined}>
				<DataTableCell>
					<span class={rows[i - 1]?.phase === need.phase ? 'sr-only' : undefined}>
						{phaseWord(need.phase)}
					</span>
				</DataTableCell>
				<DataTableCell><span class="need__text">{need.what}</span></DataTableCell>
				<DataTableCell>
					<StatusMark
						icon={met ? CircleCheck : CircleDashed}
						tone={met || !isKnown(need) ? 'quiet' : 'strong'}
						label={countOf(need)}
					/>
					{#if met || isKnown(need)}
						<span class="sr-only">{met ? 'met' : 'not met'}</span>
					{/if}
					{#if !isKnown(need) && typeof need.want === 'number'}
						<div class="under">needs {formatCount(need.want)}</div>
					{/if}
				</DataTableCell>
				{#if tested}
					<DataTableCell>
						{#if need.proof}
							<span class="need__text">{proofWords(need.proof)}</span>
						{:else}
							<span class="sr-only">none</span>
						{/if}
					</DataTableCell>
				{/if}
			</DataTableRow>
		{/each}
	</tbody>
</DataTable>

<style>
	:global(.need[data-met]) .need__text {
		color: var(--text-3);
	}
	.under {
		padding-left: calc(12px + var(--space-1));
		color: var(--text-3);
		font-size: var(--text-xs);
	}
</style>
