<script lang="ts">
	import { tick } from 'svelte';
	import { Undo2 } from '@lucide/svelte';
	import type { Fit, PointDetail, SelectedModel, Share, TrainingSource } from '$lib/api/decisions';
	import CodeBlock from '$lib/components/message-view/CodeBlock.svelte';
	import CopyIconButton from '$lib/components/shared/CopyIconButton.svelte';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import { capital, formatCount, formatDay, formatMoment, NO_VALUE } from '$lib/decisions/format';
	import {
		changeLines,
		fitCases,
		fitDifference,
		fitWindows,
		rowKey,
		sourceGroups,
		trainingGroups
	} from '$lib/decisions/learning';
	import {
		fitsLeftOut,
		hasCurve,
		isLessonFit,
		resultNote,
		resultOf,
		shareWords,
		testCases,
		testedOf,
		testKindNotes
	} from '$lib/decisions/progress';
	import { helpOf } from '$lib/decisions/progressHelp';
	import { answerWord, axisWord, roleWord, writerWord } from '$lib/decisions/words';
	import LearnedModels from './LearnedModels.svelte';
	import Part from './Part.svelte';
	import Progress from './Progress.svelte';
	import ProgressResult from './ProgressResult.svelte';
	import ProgressSteps from './ProgressSteps.svelte';
	import RequirementTable from './RequirementTable.svelte';

	interface Props {
		point: PointDetail;
		now?: number;
		onTakeBack?: (model: SelectedModel, reason: string) => Promise<string | null>;
	}

	const { point, now = Date.now(), onTakeBack }: Props = $props();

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
	const COMPARED = 'Both answered the same newer cases, which the fit had not seen.';
	/** A model for lessons is never compared with the answers without it. */
	const compared = $derived(!(point.fits ?? []).every(isLessonFit));
	const fitColumns: DataTableColumn[] = $derived([
		{ key: 'when', label: 'When', width: '116px' },
		{ key: 'question', label: 'Question', width: '180px' },
		{ key: 'result', label: 'Result', width: '206px' },
		...(compared
			? ([
					{ key: 'before', label: 'Before', width: '92px', align: 'end', tooltip: COMPARED },
					{ key: 'after', label: 'After', width: '92px', align: 'end', tooltip: COMPARED }
				] as const)
			: []),
		{
			key: 'test',
			label: 'Test cases',
			width: compared ? '150px' : '204px',
			align: 'end',
			tooltip: helpOf(point.fits ?? []).tested
		},
		{ key: 'reason', label: 'Reason' }
	]);

	const by = $derived(point.answered_by);
	const otherwise = $derived.by(() => {
		if (point.state === 'rule')
			return `A rule in code answers most cases.${by?.kind === 'model' ? ` ${by.name} answers the rest.` : ''}`;
		return by?.kind === 'model' ? `${by.name} answers every question.` : '';
	});
	const groups = $derived(trainingGroups(point.training ?? []));
	const fits = $derived(
		[...(point.fits ?? [])].sort((a, b) => Date.parse(b.at) - Date.parse(a.at) || b.id - a.id)
	);
	const isSameWriter = (above: TrainingSource | undefined, row: TrainingSource) =>
		above?.writer === row.writer && above.role === row.role;
	const sources = $derived(sourceGroups(point.sources ?? []));
	/** The digest of the model a fit made, which only a model that was chosen has on record. */
	const digestOf = (fit: Fit) =>
		[
			...(point.learned?.selected ?? []).map((model) => ({ ...model, artifact_id: model.model })),
			...(point.activations ?? [])
		].find(
			(model) =>
				model.artifact_id === fit.artifact_id &&
				model.variant === fit.variant &&
				model.axis === fit.axis &&
				model.digest
		)?.digest ?? null;
	const changes = $derived(changeLines(point.activations ?? [], point.moves ?? []));

	let open = $state<Record<string, boolean>>({});

	let table = $state<HTMLDivElement | null>(null);

	/** Opens a fit's row and goes there, from the pictures above that show less of it. */
	async function openFit(key: string): Promise<void> {
		open[key] = true;
		await tick();
		const button = [...(table?.querySelectorAll<HTMLElement>('tr[data-fit]') ?? [])]
			.find((row) => row.dataset.fit === key)
			?.querySelector('button');
		button?.scrollIntoView({ block: 'center' });
		button?.focus({ preventScroll: true });
	}

	function storedFit(fit: Fit): string {
		const { windows, counts, metrics, policy } = fit;
		return JSON.stringify({ windows, counts, metrics, policy }, null, 2);
	}
</script>

{#key point.point}
	<Progress {point} {now} onOpenFit={(key) => void openFit(key)} />
{/key}

<Part
	title="Learned models"
	help="A model can be chosen before any machine has loaded it, and loaded before it has answered."
>
	<LearnedModels learned={point.learned} {otherwise} {onTakeBack} />
</Part>

{#snippet share(of: Share | null | undefined)}
	{#if of === undefined}
		{NO_VALUE}
	{:else if of === null || of.total === 0}
		<span class="sr-only">none</span>
	{:else}
		{@const said = shareWords(of)}
		{said.main}
		{#if said.cases !== null}<div class="under">{said.cases}</div>{/if}
	{/if}
{/snippet}

{#if point.fits === undefined}
	<Part title="Fits"><p class="empty">{NO_VALUE}</p></Part>
{:else if fits.length > 0}
	<Part title="Fits">
		<DataTable label="Fits" columns={fitColumns} bind:ref={table}>
			<tbody>
				{#each fits as fit (rowKey(fit))}
					{@const key = rowKey(fit)}
					{@const expanded = open[key] === true}
					{@const difference = fitDifference(fit)}
					{@const cases = testCases(fit)}
					<DataTableRow data-fit={key}>
						<DataTableCell>
							<button
								type="button"
								class="fit__open"
								aria-expanded={expanded}
								aria-controls="fit-{key}"
								title="Click to {expanded ? 'hide' : 'show'} what this fit was tested on"
								onclick={() => (open[key] = !expanded)}
							>
								{formatMoment(fit.at)}
							</button>
						</DataTableCell>
						<DataTableCell>
							{axisWord(fit.axis)}
							<div class="under">{fit.variant}</div>
						</DataTableCell>
						<DataTableCell>
							<ProgressResult {fit} note={resultNote(fit, point.learned?.selected)} />
							{#if resultOf(fit) === 'preview' && hasCurve(fit)}
								<div class="under under--mark">preview</div>
							{/if}
						</DataTableCell>
						{#if compared}
							<DataTableCell align="end" mono>{@render share(fit.before)}</DataTableCell>
							<DataTableCell align="end" mono>{@render share(fit.after)}</DataTableCell>
						{/if}
						<DataTableCell align="end" mono>
							{#if typeof cases === 'number'}
								{formatCount(cases)}
								{#each cases > 0 ? testKindNotes(testedOf(fit)) : [] as note (note)}
									<div class="under">{note}</div>
								{/each}
							{:else if cases === undefined}
								{NO_VALUE}
							{:else}
								<span class="sr-only">none</span>
							{/if}
						</DataTableCell>
						<DataTableCell>{capital(fit.reason ?? '')}</DataTableCell>
					</DataTableRow>
					{#if expanded}
						<tr id="fit-{key}">
							<td class="fit__detail" colspan={fitColumns.length}>
								{#each [fitWindows(fit), fitCases(fit)] as line, i (i)}
									{#if line !== null}<p>{line}</p>{/if}
								{/each}
								{#if difference !== null}<p>{difference}</p>{/if}
								{#if typeof fit.artifact_id === 'number'}
									<p>
										Model {fit.artifact_id}{#if digestOf(fit) !== null}, digest
											<span class="fit__digest">{digestOf(fit)}</span>
											<CopyIconButton getText={() => digestOf(fit)} label="Copy the digest" />{/if}
									</p>
								{/if}
								<ProgressSteps {fit} />
								{#if (fit.requirements ?? []).length > 0}
									<div class="fit__needs">
										<RequirementTable
											label="What this fit was measured by"
											needs={fit.requirements ?? []}
										/>
									</div>
								{/if}
								<!-- svelte-ignore a11y_no_noninteractive_tabindex (a scroll area must take keys) -->
								<div class="fit__stored" tabindex="0" role="region" aria-label="Stored figures">
									<CodeBlock lang="json" code={storedFit(fit)} />
								</div>
							</td>
						</tr>
					{/if}
				{/each}
			</tbody>
		</DataTable>
		{#if fitsLeftOut(fits) !== null}<p class="fits__more">{fitsLeftOut(fits)}</p>{/if}
	</Part>
{/if}

<Part title="Changes">
	<ol class="changes">
		{#each changes as change (change.key)}
			<li>
				<time datetime={change.at}>{formatMoment(change.at)}</time>
				<div>
					<p class="changes__text">
						{change.text}
						{#if change.reversed}
							<StatusMark icon={Undo2} label="Reversed" tone="strong" />
						{/if}
					</p>
					{#if change.move !== null}
						{#if change.move.facts.length > 0}
							<dl class="changes__facts">
								{#each change.move.facts as fact (fact.label)}
									<div>
										<dt>{fact.label}</dt>
										<dd>{fact.value}</dd>
									</div>
								{/each}
							</dl>
						{/if}
						<p class="under">
							{#if change.move.source.href !== null}
								<a
									class="link"
									href={change.move.source.href}
									target="_blank"
									rel="external noopener noreferrer"
								>
									{change.move.source.text}
								</a>
							{:else}
								{change.move.source.text}
							{/if}
						</p>
					{/if}
				</div>
			</li>
		{:else}
			<li class="changes__none">
				{point.activations === undefined && point.moves === undefined
					? NO_VALUE
					: 'Nothing has changed at this point.'}
			</li>
		{/each}
	</ol>
</Part>

{#if point.training === undefined}
	<Part title="Examples"><p class="empty">{NO_VALUE}</p></Part>
{:else if groups.length > 0}
	<Part title="Examples">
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
	.under--mark {
		padding-left: calc(12px + var(--space-1));
	}
	.fits__more {
		margin-top: var(--space-2);
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.empty,
	.changes > .changes__none {
		display: block;
		color: var(--text-3);
		font-size: var(--text-sm);
		line-height: 1.5;
	}
	.fit__open {
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--text-strong);
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.fit__open:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.fit__open:focus-visible,
	.fit__stored:focus-visible,
	.link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.fit__detail {
		padding: var(--space-3) 0 var(--space-4);
		border-bottom: var(--hairline) solid var(--border-subtle);
		color: var(--text-2);
		font-size: var(--text-sm);
		line-height: 1.6;
	}
	.fit__digest {
		overflow-wrap: anywhere;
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
	.fit__needs {
		margin-block: var(--space-3);
	}
	.fit__stored {
		max-height: 360px;
		margin-top: var(--space-2);
		overflow: auto;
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
