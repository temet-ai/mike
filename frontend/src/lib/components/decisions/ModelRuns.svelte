<script lang="ts">
	import { SvelteSet } from 'svelte/reactivity';
	import type { ModelRun, ScoredSet } from '$lib/api/decisions';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import TitleHint from '$lib/components/shared/TitleHint.svelte';
	import { Button } from '$lib/components/ui/button';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { ShareBar } from '$lib/components/ui/share-bar';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import {
		capital,
		formatCount,
		formatMoment,
		formatProbability,
		NO_VALUE
	} from '$lib/decisions/format';
	import { gainOf, inUse, scoreGroups, secondsOf, totalsOf } from '$lib/decisions/modelRuns';
	import { formatSpan } from '$lib/time';
	import Gain from './Gain.svelte';
	import ModelRunQuestions from './ModelRunQuestions.svelte';
	import RightOf from './RightOf.svelte';
	import WentMark from './WentMark.svelte';

	/** The model that answers the decision points, and the trainings that made it. */
	interface Props {
		/** Newest first. Null until the first answer. */
		runs: ModelRun[] | null;
		/** The names of the points, by id. */
		labels?: ReadonlyMap<string, string>;
		/** The model named in the settings, shown while no training has put one in use. */
		current?: string | null;
	}

	const { runs, labels, current = null }: Props = $props();
	const uid = $props.id();

	const HELP =
		'A small local model, reader, answers every question that a rule does not settle. A larger one, mike-decisions, answers past questions for it to learn from. Both are trained again at any hour, and a new one is used as soon as it is ready.';
	const NEWEST = 5;

	const COLUMNS: DataTableColumn[] = [
		{ key: 'finished', label: 'Finished', width: '136px' },
		{ key: 'went', label: 'Result' },
		{
			key: 'examples',
			label: 'New examples',
			width: '152px',
			align: 'end',
			tooltip:
				'Cases that no earlier training used. The line under it counts all cases of this training, with the older ones it used again.'
		},
		{
			key: 'test',
			label: 'Right on outcomes',
			width: '196px',
			align: 'end',
			tooltip: 'Cases it never saw, where something that happened later showed the right answer.'
		},
		{
			key: 'labelled',
			label: 'Right on labelled cases',
			width: '196px',
			align: 'end',
			tooltip:
				'Cases it never saw, which several Claude models answered the same way, each on its own.'
		},
		{ key: 'questions', label: 'Scores by question', width: '164px', align: 'end' },
		{ key: 'took', label: 'Took', width: '96px', align: 'end' }
	];

	const live = $derived(runs === null ? null : inUse(runs));
	const totals = $derived(live === null ? null : totalsOf(live));
	const measures = $derived(
		totals === null
			? []
			: [
					{
						label: 'This model, on cases it never saw',
						right: totals.after,
						tone: 'info' as const
					},
					{ label: 'The model before it', right: totals.before, tone: 'quiet' as const },
					{ label: 'Always the commonest answer', right: totals.always, tone: 'quiet' as const }
				]
	);

	let all = $state(false);
	const shown = $derived((runs ?? []).filter((_, i) => all || i < NEWEST));
	const older = $derived((runs ?? []).length - shown.length);
	const open = new SvelteSet<number>();

	const labelOf = (point: string) => labels?.get(point) ?? capital(point.replaceAll('_', ' '));
	const toggle = (id: number) => (open.has(id) ? open.delete(id) : open.add(id));

	function changes(run: ModelRun): { better: number; worse: number } {
		const groups = scoreGroups(run.questions);
		const count = (key: string) => groups.find((group) => group.key === key)?.rows.length ?? 0;
		return { better: count('better'), worse: count('worse') };
	}
	function reason(run: ModelRun): string | null {
		// A failure is copied from the log of the training, whose lines start with the time.
		const why = (run.why ?? '').replace(/^\d{2}:\d{2}:\d{2} /, '');
		// "Training failed" says no more than the word above it.
		// A model's name keeps its small letter.
		if (why !== '' && why !== 'training failed')
			return why.startsWith('mike-') ? why : capital(why);
		return run.went === 'failed' ? 'No reason was recorded.' : null;
	}
</script>

{#snippet untrained()}
	{#if current}<p class="model__name">{current}</p>{/if}
{/snippet}

{#snippet score(run: ModelRun, set: ScoredSet)}
	{@const after = run.scores[`after_${set}`]}
	{@const before = run.scores[`before_${set}`]}
	{#if after === undefined && before === undefined}
		{NO_VALUE}
	{:else}
		{#if after !== undefined}
			<span class="after">
				<Gain gain={gainOf({ before: before?.right, after: after.right })} />
				<RightOf right={after.right} cases={after.cases} />
			</span>
		{/if}
		{#if before !== undefined}
			<div class="under">old model: {formatCount(before.right)} of {formatCount(before.cases)}</div>
		{/if}
	{/if}
{/snippet}

<section
	class="edge mech-group"
	style:--edge-pad="1px"
	aria-labelledby="{uid}-title"
	aria-busy={runs === null}
>
	<div class="head">
		<h2 class="machine" id="{uid}-title">Decision model</h2>
		<TitleHint text={HELP} title="Decision model" size={12} />
	</div>

	{#if runs === null}
		<p class="sr-only" role="status">Loading the trainings</p>
		<div class="summary" aria-hidden="true">
			<Skeleton style="width: 60%" />
			<Skeleton style="width: 100%" />
		</div>
	{:else if runs.length === 0}
		<div class="none">
			{@render untrained()}
			<p>No trainings yet. The first one will show here.</p>
		</div>
	{:else}
		{#if live === null}
			<div class="none">
				{@render untrained()}
				<p>
					{current
						? 'in use, and no training has replaced it yet'
						: 'No training has put a new model in use yet.'}
				</p>
			</div>
		{:else}
			<div class="summary">
				<div class="model">
					<p class="model__name">{live.name ?? NO_VALUE}</p>
					<p class="model__since">in use since {formatMoment(live.finished_at)}</p>
				</div>
				{#if totals !== null}
					<dl class="measures" aria-label="Right on cases it never saw">
						{#each measures as measure (measure.label)}
							<div class="measure" data-first={measure.tone === 'info' ? '' : undefined}>
								<dt>{measure.label}</dt>
								<dd>
									{#if measure.right === null}
										{NO_VALUE}
									{:else}
										<span class="measure__share">
											{formatProbability(measure.right / totals.cases)}
										</span>
										<span class="measure__count">
											right on {formatCount(measure.right)} of {formatCount(totals.cases)}
										</span>
										<ShareBar
											size="thin"
											class="measure__bar"
											segments={[{ value: measure.right, tone: measure.tone }]}
											max={totals.cases}
										/>
									{/if}
								</dd>
							</div>
						{/each}
					</dl>
				{:else}
					<p class="model__since">No scores were recorded.</p>
				{/if}
			</div>
		{/if}

		<DataTable label="Trainings" columns={COLUMNS} class="model-runs">
			{#each shown as run (run.id)}
				{@const expanded = open.has(run.id)}
				{@const why = reason(run)}
				<tbody class="run" data-run={run.id}>
					<DataTableRow class="run__row">
						<DataTableCell>
							{#if run.questions.length > 0}
								<button
									type="button"
									class="run__open"
									aria-expanded={expanded}
									aria-controls="{uid}-{run.id}"
									onclick={() => toggle(run.id)}
								>
									<DisclosureMarker open={expanded} />
									{formatMoment(run.finished_at)}
								</button>
							{:else}
								<span class="run__closed">{formatMoment(run.finished_at)}</span>
							{/if}
						</DataTableCell>
						<DataTableCell>
							<WentMark went={run.went} />
							{#if run.went === 'live' && run.name}<div class="under">{run.name}</div>{/if}
							{#if why}<div class="under">{why}</div>{/if}
						</DataTableCell>
						<DataTableCell align="end" mono>
							{run.examples.new === undefined ? NO_VALUE : formatCount(run.examples.new)}
							{#if run.examples.outcomes !== undefined && run.examples.labels !== undefined}
								<div class="under">
									of {formatCount(run.examples.outcomes + run.examples.labels)} used
								</div>
							{/if}
						</DataTableCell>
						<DataTableCell align="end" mono>{@render score(run, 'test')}</DataTableCell>
						<DataTableCell align="end" mono>{@render score(run, 'labelled')}</DataTableCell>
						<DataTableCell align="end">
							{#if run.questions.length > 0}
								{@const { better, worse } = changes(run)}
								<span class={worse > 0 ? 'worse' : undefined}>{formatCount(worse)} worse</span>,
								{formatCount(better)} better
								<div class="under">of {formatCount(run.questions.length)}</div>
							{:else}
								{NO_VALUE}
							{/if}
						</DataTableCell>
						<DataTableCell align="end" wrap={false}>
							{@const seconds = secondsOf(run)}
							{seconds === null ? NO_VALUE : formatSpan(seconds)}
						</DataTableCell>
					</DataTableRow>
				</tbody>
				{#if expanded}
					<tbody id="{uid}-{run.id}">
						<tr>
							<td class="scores" colspan={COLUMNS.length}>
								<ModelRunQuestions
									questions={run.questions}
									{labelOf}
									label="Scores of the training of {formatMoment(run.finished_at)}"
								/>
							</td>
						</tr>
					</tbody>
				{/if}
			{/each}
		</DataTable>
		{#if older > 0}
			<div class="older">
				<Button variant="outline" size="sm" onclick={() => (all = true)}>
					Older trainings ({formatCount(older)})
				</Button>
			</div>
		{/if}
	{/if}
</section>

<style>
	.head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 44px;
		padding: 0 var(--space-3);
	}
	.head > h2 {
		margin: 0;
		color: var(--text-1);
		font-size: var(--text-xs);
	}
	.none {
		margin: 0;
		padding: var(--space-3) var(--space-3) var(--space-4);
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.summary {
		display: grid;
		grid-template-columns: minmax(260px, 1fr) minmax(0, 3fr);
		align-items: center;
		gap: var(--space-6);
		padding: var(--space-2) var(--space-3) var(--space-5);
	}
	.none > p,
	.model > p,
	.model__since {
		margin: 0;
	}
	.model__name {
		color: var(--text-strong);
		font: var(--weight-display) var(--text-xl) / var(--leading-tight) var(--font-display);
		font-variant-numeric: lining-nums;
		white-space: nowrap;
	}
	.model__since {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.model > .model__since {
		margin-top: var(--space-1);
	}
	.measures {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: var(--space-6);
		margin: 0;
	}
	.measure dt {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.measure dd {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-1) var(--space-2);
		margin: var(--space-1) 0 0;
		font-variant-numeric: tabular-nums lining-nums;
	}
	.measure__share {
		color: var(--text-2);
		font: var(--weight-display) var(--text-xl) / var(--leading-tight) var(--font-display);
		font-variant-numeric: tabular-nums lining-nums;
	}
	.measure[data-first] .measure__share {
		color: var(--text-strong);
	}
	.measure__count {
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.measure :global(.measure__bar) {
		flex: 0 0 100%;
	}
	:global(.model-runs) {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.run {
		position: relative;
	}
	.run :global([data-slot='status-mark']) {
		line-height: inherit;
	}
	.run__open {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--text-strong);
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	/* The whole row opens it. */
	.run__open::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.run__open:focus-visible {
		outline: none;
	}
	.run__open:focus-visible::after {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
	/* In line with the times that have a marker before them. */
	.run__closed {
		padding-left: calc(10px + var(--space-2));
	}
	.after {
		display: inline-flex;
		gap: var(--space-2);
	}
	.under {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.worse {
		color: var(--status-danger-fg);
	}
	.scores {
		padding: var(--space-3);
		border-bottom: var(--hairline) solid var(--border-subtle);
	}
	.older {
		display: flex;
		justify-content: center;
		padding: var(--space-3);
	}
</style>
