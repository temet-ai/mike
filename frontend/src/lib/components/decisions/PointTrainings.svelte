<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { formatCount, formatMoment } from '$lib/decisions/format';
	import { gainOf, setWord, type PointQuestionRuns } from '$lib/decisions/modelRuns';
	import { axisWord } from '$lib/decisions/words';
	import Gain from './Gain.svelte';
	import RightOf from './RightOf.svelte';
	import WentMark from './WentMark.svelte';

	/** How one point's questions scored in each training of the model. */
	interface Props {
		groups: PointQuestionRuns[];
	}

	const { groups }: Props = $props();

	const NEWEST = 5;
	let all = $state(false);
	const older = $derived(
		all ? 0 : Math.max(0, ...groups.map((group) => group.runs.length - NEWEST))
	);

	const COLUMNS: DataTableColumn[] = [
		{ key: 'question', label: 'Question' },
		{ key: 'finished', label: 'Training', width: '130px' },
		{ key: 'went', label: 'Result', width: '170px' },
		{ key: 'cases', label: 'Cases', width: '80px', align: 'end' },
		{ key: 'before', label: 'Old model', width: '120px', align: 'end' },
		{ key: 'after', label: 'New model', width: '120px', align: 'end' },
		{ key: 'gain', label: 'Change', width: '90px', align: 'end' },
		{
			key: 'always',
			label: 'Commonest answer',
			width: '172px',
			align: 'end',
			tooltip:
				'How many would be right if the answer were always the one most often right for that question.'
		}
	];
</script>

<DataTable label="Trainings" columns={COLUMNS}>
	{#each groups as group (group.key)}
		<tbody>
			{#each group.runs.filter((_, i) => all || i < NEWEST) as { run, score }, i (run.id)}
				<DataTableRow>
					<DataTableCell>
						<div class={i === 0 ? undefined : 'sr-only'}>
							{axisWord(group.axis)}
							<div class="under">{setWord(group.set)}</div>
						</div>
					</DataTableCell>
					<DataTableCell>{formatMoment(run.finished_at)}</DataTableCell>
					<DataTableCell><WentMark went={run.went} /></DataTableCell>
					<DataTableCell align="end" mono>{formatCount(score.cases)}</DataTableCell>
					<DataTableCell align="end" mono>
						<RightOf right={score.before} cases={score.cases} />
					</DataTableCell>
					<DataTableCell align="end" mono>
						<RightOf right={score.after} cases={score.cases} />
					</DataTableCell>
					<DataTableCell align="end" mono><Gain gain={gainOf(score)} /></DataTableCell>
					<DataTableCell align="end" mono>
						<RightOf right={score.always_the_same} cases={score.cases} />
					</DataTableCell>
				</DataTableRow>
			{/each}
		</tbody>
	{/each}
</DataTable>
{#if older > 0}
	<div class="older">
		<Button variant="outline" size="sm" onclick={() => (all = true)}>
			Older trainings ({formatCount(older)})
		</Button>
	</div>
{/if}

<style>
	.older {
		display: flex;
		justify-content: center;
		padding-top: var(--space-3);
	}
	.under {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
</style>
