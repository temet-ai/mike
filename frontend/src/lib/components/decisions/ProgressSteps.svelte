<script lang="ts">
	import type { Fit } from '$lib/api/decisions';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { wholePercent } from '$lib/components/ui/rate-cell';
	import { formatCount, NO_VALUE } from '$lib/decisions/format';
	import { sentence } from '$lib/decisions/learning';
	import { fixedAnswer, mayPrintShare, resultOf, testedOf } from '$lib/decisions/progress';
	import { helpOf } from '$lib/decisions/progressHelp';

	/** Every number of a fit's learning curve, one row for each part of the sessions it learned from. */
	interface Props {
		fit: Fit;
	}

	const { fit }: Props = $props();

	const columns: DataTableColumn[] = $derived([
		{ key: 'part', label: 'Learned from', width: '150px' },
		{ key: 'sessions', label: 'Sessions', width: '86px', align: 'end' },
		{ key: 'cases', label: 'Cases', width: '70px', align: 'end' },
		{ key: 'right', label: 'Right', width: '96px', align: 'end' },
		{ key: 'share', label: 'Share', width: '64px', align: 'end' },
		{
			key: 'same',
			label: 'Always the same answer',
			width: '136px',
			align: 'end',
			tooltip: helpOf([fit]).same
		},
		{ key: 'loss', label: 'Log loss', width: '70px', align: 'end' },
		{ key: 'test', label: 'Test sessions', width: '86px', align: 'end' },
		{ key: 'whole', label: 'For the point', width: '90px', align: 'end' },
		{ key: 'note', label: 'Note' }
	]);
	const title = $derived(resultOf(fit) === 'preview' ? 'Preview' : 'Learning curve');
	const kind = $derived(testedOf(fit).kind);

	const number = (value: number | null | undefined) =>
		value === null || value === undefined ? '' : formatCount(value);
	/** The fields count every lesson as one that stands for the point, which it does not. */
	const whole = (value: number | null) => (kind === 'lessons' ? '' : number(value));
</script>

{#if (fit.curve ?? []).length > 0}
	<div class="steps" data-slot="progress-steps">
		<p class="panel-subhd" aria-hidden="true">{title}</p>
		<DataTable label={title} {columns}>
			<tbody>
				{#each fit.curve ?? [] as step (step.percent)}
					{@const measured = step.right !== null && step.tested !== null}
					{@const of = (right: number | null) =>
						right === null || step.tested === null
							? ''
							: `${formatCount(right)} of ${formatCount(step.tested)}`}
					<DataTableRow>
						<DataTableCell>{step.percent}% of the sessions</DataTableCell>
						<DataTableCell align="end" mono>{number(step.groups)}</DataTableCell>
						<DataTableCell align="end" mono>{number(step.cases)}</DataTableCell>
						<DataTableCell align="end" mono>{of(step.right)}</DataTableCell>
						<DataTableCell align="end" mono>
							{#if step.right !== null && step.tested !== null && mayPrintShare(kind, step.tested)}
								{wholePercent(step.right, step.tested)}%
							{/if}
						</DataTableCell>
						<DataTableCell align="end" mono>{of(fixedAnswer(step))}</DataTableCell>
						<DataTableCell align="end" mono>
							{measured ? (step.log_loss?.toFixed(2) ?? NO_VALUE) : ''}
						</DataTableCell>
						<DataTableCell align="end" mono>{number(step.tested_groups)}</DataTableCell>
						<DataTableCell align="end" mono>{whole(step.tested_whole)}</DataTableCell>
						<DataTableCell>{step.why ? sentence(step.why) : ''}</DataTableCell>
					</DataTableRow>
				{/each}
			</tbody>
		</DataTable>
	</div>
{:else}
	<p data-slot="progress-steps">
		{fit.curve === undefined ? NO_VALUE : 'No curve was recorded for this fit.'}
	</p>
{/if}

<style>
	.steps {
		margin-block: var(--space-3);
	}
	.steps > p {
		color: var(--text-1);
	}
</style>
