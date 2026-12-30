<script lang="ts">
	import { Undo2 } from '@lucide/svelte';
	import type { ModelRun, PointDetail, TrainingSource } from '$lib/api/decisions';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import { formatCount, formatDay, formatMoment, NO_VALUE } from '$lib/decisions/format';
	import { sourceGroups, trainingGroups } from '$lib/decisions/learning';
	import { pointRuns } from '$lib/decisions/modelRuns';
	import { moveLines } from '$lib/decisions/moves';
	import { answerWord, axisWord, roleWord, writerWord } from '$lib/decisions/words';
	import Part from './Part.svelte';
	import PointTrainings from './PointTrainings.svelte';

	interface Props {
		point: PointDetail;
		/** Every training of the decision model, newest first. */
		runs?: ModelRun[];
		now?: number;
	}

	const { point, runs = [], now = Date.now() }: Props = $props();

	const EXAMPLES: DataTableColumn[] = [
		{ key: 'question', label: 'Question' },
		{ key: 'writer', label: 'Writer', width: '180px' },
		{ key: 'answer', label: 'Answer', width: '200px' },
		{ key: 'examples', label: 'Examples', width: '90px', align: 'end' },
		{
			key: 'sessions',
			label: 'Sessions',
			width: '96px',
			align: 'end',
			tooltip: 'Separate sessions or tasks. Ten examples from one session count as one.'
		},
		{ key: 'first', label: 'First', width: '100px', align: 'end' },
		{ key: 'last', label: 'Last', width: '100px', align: 'end' }
	];
	const SOURCES: DataTableColumn[] = [
		{ key: 'question', label: 'Question', width: '220px' },
		{ key: 'observes', label: 'What it reads' }
	];

	const groups = $derived(trainingGroups(point.training ?? []));
	const isSameWriter = (above: TrainingSource | undefined, row: TrainingSource) =>
		above?.writer === row.writer && above.role === row.role;
	const sources = $derived(sourceGroups(point.sources ?? []));
	const trainings = $derived(pointRuns(runs, point.point));
	const moves = $derived(moveLines(point.moves ?? []));
</script>

<Part title="Changes">
	<ol class="changes">
		{#each moves as move (move.key)}
			<li>
				<time datetime={move.at}>{formatMoment(move.at)}</time>
				<div>
					<p class="changes__text">
						{move.what}
						{#if move.reverses}
							<StatusMark icon={Undo2} label="Reversed" tone="strong" />
						{/if}
					</p>
					{#if move.facts.length > 0}
						<dl class="changes__facts">
							{#each move.facts as fact (fact.label)}
								<div>
									<dt>{fact.label}</dt>
									<dd>{fact.value}</dd>
								</div>
							{/each}
						</dl>
					{/if}
					<p class="under">
						{#if move.source.href !== null}
							<a
								class="link"
								href={move.source.href}
								target="_blank"
								rel="external noopener noreferrer"
							>
								{move.source.text}
							</a>
						{:else}
							{move.source.text}
						{/if}
					</p>
				</div>
			</li>
		{:else}
			<li class="changes__none">
				{point.moves === undefined ? NO_VALUE : 'No change of model is recorded here.'}
			</li>
		{/each}
	</ol>
</Part>

{#if trainings.length > 0}
	<Part
		title="Trainings"
		help="How often the decision model was right on this point's questions before and after each training, on cases it never saw. Outcomes are cases where something that happened later showed the right answer. Labelled cases are ones that several Claude models answered the same way, each on its own."
	>
		<PointTrainings groups={trainings} />
	</Part>
{/if}

{#if point.training === undefined || groups.length > 0}
	<Part
		title="Examples"
		help="Every proven case so far, whatever the window above. mike's decision model is trained on these, apart from those marked only for testing."
	>
		{#if point.training === undefined}
			<p class="empty">{NO_VALUE}</p>
		{:else}
			<DataTable label="Examples" columns={EXAMPLES}>
				{#each groups as group (group.key)}
					<tbody>
						{#each group.rows as row, i (i)}
							<DataTableRow>
								<DataTableCell>
									{#if i === 0}
										{axisWord(group.axis)}
										<div class="under">{group.variant}</div>
									{:else}
										<span class="sr-only">{axisWord(group.axis)}</span>
									{/if}
								</DataTableCell>
								<DataTableCell>
									<div class={isSameWriter(group.rows[i - 1], row) ? 'sr-only' : undefined}>
										{writerWord(row.writer)}
										{#if row.role === 'test_only'}
											<div class="under">{roleWord(row.role)}</div>
										{/if}
									</div>
								</DataTableCell>
								<DataTableCell>{answerWord(row.target)}</DataTableCell>
								<DataTableCell align="end" mono>{formatCount(row.examples)}</DataTableCell>
								<DataTableCell align="end" mono>{formatCount(row.groups)}</DataTableCell>
								<DataTableCell align="end">{formatDay(row.first_at, now)}</DataTableCell>
								<DataTableCell align="end">{formatDay(row.last_at, now)}</DataTableCell>
							</DataTableRow>
						{/each}
					</tbody>
				{/each}
			</DataTable>
		{/if}
	</Part>
{/if}

{#if sources.length > 0}
	<Part
		id="sources"
		title="Sources"
		help="Where evidence about this point can come from, and what mike does with it."
	>
		<DataTable label="Sources" columns={SOURCES}>
			{#each sources as source (source.key)}
				<tbody>
					<tr>
						<th class="source" scope="rowgroup" colspan={SOURCES.length}>
							<span class="source__name">{source.source}</span>
							<span>{writerWord(source.writer)}</span>
							<span>{roleWord(source.role)}</span>
							{#if source.reason}<p class="source__reason">{source.reason}</p>{/if}
						</th>
					</tr>
					{#each source.reads as read, i (i)}
						<DataTableRow>
							<DataTableCell>
								{#each read.axes as axis (axis)}<div>{axisWord(axis)}</div>{/each}
							</DataTableCell>
							<DataTableCell>
								{read.observes}
								{#if source.reason === null && read.reason}
									<div class="under">{read.reason}</div>
								{/if}
							</DataTableCell>
						</DataTableRow>
					{/each}
				</tbody>
			{/each}
		</DataTable>
	</Part>
{/if}

<style>
	.under {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.empty,
	.changes > .changes__none {
		display: block;
		color: var(--text-3);
		font-size: var(--text-sm);
		line-height: 1.5;
	}
	.link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.source {
		padding: var(--space-3) 0 var(--space-1);
		color: var(--text-3);
		font-size: var(--text-xs);
		font-weight: var(--weight-body);
		line-height: 1.5;
		text-align: left;
	}
	.source > span {
		margin-right: var(--space-4);
	}
	.source > .source__name {
		color: var(--text-strong);
		font-size: var(--text-md);
	}
	.source__reason {
		color: var(--text-2);
	}
	.changes {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.changes > li {
		display: grid;
		grid-template-columns: 130px minmax(0, 1fr);
		padding-block: var(--space-2);
		font-size: var(--text-sm);
		line-height: 1.5;
	}
	.changes > li + li {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.changes time {
		color: var(--text-3);
	}
	.changes__text {
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
	.changes__text :global([data-slot='status-mark']) {
		margin-left: var(--space-2);
	}
	.changes__facts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-5);
		margin: var(--space-1) 0;
		font-size: var(--text-xs);
	}
	.changes__facts > div {
		display: flex;
		gap: var(--space-2);
	}
	.changes__facts dt {
		color: var(--text-3);
	}
	.changes__facts dd {
		margin: 0;
		color: var(--text-1);
		font-variant-numeric: tabular-nums lining-nums;
	}
	.link {
		color: var(--interactive-active-fg);
		text-underline-offset: 2px;
	}
</style>
