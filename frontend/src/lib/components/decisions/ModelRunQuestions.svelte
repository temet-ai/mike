<script lang="ts">
	import type { QuestionScore } from '$lib/api/decisions';
	import {
		DataTable,
		DataTableCell,
		DataTableGroupRow,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { formatCount } from '$lib/decisions/format';
	import { pointHref } from '$lib/decisions/links';
	import { gainOf, scoreGroups, setWord, splitQuestion } from '$lib/decisions/modelRuns';
	import { axisWord, counted } from '$lib/decisions/words';
	import Gain from './Gain.svelte';
	import RightOf from './RightOf.svelte';

	/** The score of each question in one training. */
	interface Props {
		questions: QuestionScore[];
		/** The name of a point as the page shows it. */
		labelOf: (point: string) => string;
		/** Names the table: "Scores of 26 Dec 00:19". */
		label: string;
	}

	const { questions, labelOf, label }: Props = $props();

	const compared = $derived(questions.some((row) => row.before !== undefined));
	const columns = $derived<DataTableColumn[]>([
		{ key: 'point', label: 'Decision point', width: '230px' },
		{ key: 'question', label: 'Question' },
		{ key: 'set', label: 'Checked on', width: '140px' },
		{ key: 'cases', label: 'Cases', width: '80px', align: 'end' },
		...(compared
			? [{ key: 'before', label: 'Old model', width: '120px', align: 'end' as const }]
			: []),
		{ key: 'after', label: 'New model', width: '120px', align: 'end' },
		...(compared ? [{ key: 'gain', label: 'Change', width: '90px', align: 'end' as const }] : []),
		{
			key: 'always',
			label: 'Commonest answer',
			width: '172px',
			align: 'end',
			tooltip:
				'How many would be right if the answer were always the one most often right for that question.'
		}
	]);
	const groups = $derived(scoreGroups(questions));
</script>

<!-- svelte-ignore a11y_no_noninteractive_tabindex (a box that scrolls has to be reachable by keyboard) -->
<div class="scores" role="region" aria-label={label} tabindex="0">
	<DataTable {label} {columns} stickyTop="0px">
		{#each groups as group (group.key)}
			<tbody data-group={group.key}>
				<DataTableGroupRow
					colspan={columns.length}
					label={group.label}
					note={counted(group.rows.length, 'score')}
				/>
				{#each group.rows as row (`${row.set}/${row.question}`)}
					{@const { point, axis } = splitQuestion(row.question)}
					<DataTableRow>
						<DataTableCell>
							<a class="scores__point" href={pointHref(point, { tab: 'learning' })}>
								{labelOf(point)}
							</a>
						</DataTableCell>
						<DataTableCell>{axisWord(axis)}</DataTableCell>
						<DataTableCell tone="quiet">{setWord(row.set)}</DataTableCell>
						<DataTableCell align="end" mono>{formatCount(row.cases)}</DataTableCell>
						{#if compared}
							<DataTableCell align="end" mono>
								<RightOf right={row.before} cases={row.cases} />
							</DataTableCell>
						{/if}
						<DataTableCell align="end" mono>
							<RightOf right={row.after} cases={row.cases} />
						</DataTableCell>
						{#if compared}
							<DataTableCell align="end" mono><Gain gain={gainOf(row)} /></DataTableCell>
						{/if}
						<DataTableCell align="end" mono>
							<RightOf right={row.always_the_same} cases={row.cases} />
						</DataTableCell>
					</DataTableRow>
				{/each}
			</tbody>
		{/each}
	</DataTable>
</div>

<style>
	.scores {
		--dt-cell-y: 6px;
		--dt-edge-x: var(--space-3);
		max-height: 420px;
		overflow-y: auto;
		border: var(--hairline) solid var(--border-subtle);
		background: var(--surface-bg);
	}
	.scores:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
	.scores__point {
		color: var(--text-strong);
		text-decoration: none;
	}
	.scores__point:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.scores__point:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
</style>
