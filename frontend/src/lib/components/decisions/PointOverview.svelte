<script lang="ts">
	import { CircleCheck, CircleX } from '@lucide/svelte';
	import { HELD_DAYS } from '$lib/api/decisions';
	import type {
		DecisionMode,
		HeldComparison,
		PointDetail,
		PromptTimes,
		WindowDays
	} from '$lib/api/decisions';
	import {
		DataTable,
		DataTableCell,
		DataTableGroupRow,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import TitleHint from '$lib/components/shared/TitleHint.svelte';
	import { Select } from '$lib/components/ui/select';
	import { ShareBar } from '$lib/components/ui/share-bar';
	import { TimeBar } from '$lib/components/ui/time-bar';
	import {
		formatCount,
		formatDay,
		formatMoment,
		formatMs,
		NO_VALUE,
		windowLabel
	} from '$lib/decisions/format';
	import { pointHref } from '$lib/decisions/links';
	import { versionName } from '$lib/decisions/list';
	import { QUESTION_OF } from '$lib/decisions/points';
	import { nameOf, type DetailLine } from '$lib/decisions/weekly';
	import { actionWords, counted, MODES, modeWord, outcomeWords } from '$lib/decisions/words';
	import DecisionWeeks from './DecisionWeeks.svelte';
	import HeldLessons from './HeldLessons.svelte';
	import Part from './Part.svelte';
	import PartRow from './PartRow.svelte';
	import Terms from './Terms.svelte';

	interface Props {
		point: PointDetail;
		days: WindowDays;
		weeks?: string[];
		/** The weekly lines, when there are any. */
		lines?: DetailLine[];
		/** Null or left out while it is not known: the section is then not there. */
		held?: HeldComparison[] | null;
		saving?: boolean;
		modeError?: string | null;
		onMode?: (mode: DecisionMode) => void;
		now?: number;
	}

	const {
		point,
		days,
		weeks = [],
		lines = [],
		held = null,
		saving = false,
		modeError = null,
		onMode,
		now = Date.now()
	}: Props = $props();

	const TIME_HELP = 'The solid part runs to the median, the pale part to the 95% time.';
	const MODE_HELP =
		'On: mike acts on the answer. Record only: mike asks and stores the answer, and does nothing with it. Off: mike does not ask.';

	/** What the select shows. A refused save falls back to the mode still in force. */
	let mode = $derived.by(() => {
		void modeError;
		return point.policy?.mode ?? 'on';
	}) as string;

	const question = $derived(QUESTION_OF[point.point]);
	const by = $derived(point.answered_by);
	const learned = $derived(point.learning?.active ?? 0);
	const volume = $derived(point.volume);
	const effects = $derived(point.effects);

	const joined = (parts: [number | undefined, string][]) =>
		parts.flatMap(([n, words]) => (n ? [`${formatCount(n)} ${words}`] : [])).join(', ');

	interface Step {
		name: string;
		count: number | null | undefined;
		note: string;
	}
	const steps = $derived.by<Step[]>(() => {
		const bypassed = volume?.bypassed ?? [];
		const unused =
			volume?.answered === undefined || volume.applied === undefined
				? 0
				: volume.answered - volume.applied;
		return [
			{
				name: 'Could be asked',
				count: volume?.eligible,
				note:
					volume?.eligible === null
						? 'Skipped questions are not counted for this point yet.'
						: joined(bypassed.map((skip) => [skip.count, skip.reason]))
			},
			{
				name: 'Asked',
				count: volume?.asked,
				note: joined([
					[volume?.by_rule, 'more settled by a rule'],
					[volume?.by_fit, 'more by a learned model'],
					[volume?.reused, 'more from an earlier equal question'],
					[volume?.lost, 'may be missing from these counts']
				])
			},
			{
				name: 'Answered',
				count: volume?.answered,
				note: joined([
					[volume?.timeouts, 'timed out'],
					[volume?.refused, 'not sent'],
					[volume?.errors, 'failed']
				])
			},
			{
				name: 'Applied',
				count: volume?.applied,
				note: joined([[unused > 0 ? unused : 0, 'answered and left unused']])
			},
			{
				name: 'Took effect',
				count: effects?.recorded === 0 ? null : effects?.delivered,
				note:
					effects?.recorded === 0
						? 'No receipt is recorded for this point yet.'
						: joined([[effects?.failed, 'did not']])
			}
		];
	});
	const most = $derived(Math.max(0, ...steps.map((step) => step.count ?? 0)));

	const versions = $derived(
		[...(point.versions ?? [])].sort((a, b) => Date.parse(b.last_at) - Date.parse(a.last_at))
	);
	const machines = $derived(
		[...(point.machines ?? [])].sort(
			(a, b) => a.machine.localeCompare(b.machine) || a.model.localeCompare(b.model)
		)
	);
	const slowest = $derived(
		Math.max(0, ...[...versions, ...machines].map((row) => row.p95_ms ?? row.p50_ms ?? 0))
	);
	/** The model before the present one, unless a row of the table by version already gives its time. */
	const earlier = $derived.by(() => {
		const before = point.earlier ?? null;
		const listed = versions.some((row) => nameOf(row.model) === nameOf(before?.model ?? ''));
		return listed && !noCalls ? null : before;
	});
	const prompts = $derived(
		[...(point.prompt_times ?? [])].sort((a, b) => a.machine.localeCompare(b.machine))
	);
	const atPrompt = $derived(prompts.filter((row) => row.at_step !== true));
	const atStep = $derived(prompts.filter((row) => row.at_step === true));
	/** Prompts a machine has to have before its share says anything, and how many have to be in time. */
	const [ENOUGH_PROMPTS, TARGET] = [100, 0.95];
	const PROMPT_COLUMNS: DataTableColumn[] = [
		{ key: 'machine', label: 'Machine', width: '200px' },
		{ key: 'in_time', label: 'In time', width: '260px' },
		{ key: 'target', label: 'Target', width: '220px' },
		{ key: 'median', label: 'Median', width: '96px', align: 'end' },
		{ key: 'p95', label: '95%', width: '96px', align: 'end' },
		{ key: 'skipped', label: 'Skipped', width: '96px', align: 'end' },
		{ key: 'last', label: 'Last', align: 'end' }
	];
	const noCalls = $derived(volume?.asked === 0);

	function timeColumns(first: string): DataTableColumn[] {
		return [
			{ key: 'name', label: first, width: '180px' },
			{ key: 'asked', label: 'Asked', width: '84px', align: 'end' },
			{ key: 'median', label: 'Median', width: '84px', align: 'end' },
			{ key: 'p95', label: '95%', width: '92px', align: 'end' },
			{ key: 'bar', label: 'Compared' }
		];
	}
	const VERSION_COLUMNS = timeColumns('Questions and model');
	const MACHINE_COLUMNS = timeColumns('Machine and model');
	const USE_COLUMNS: DataTableColumn[] = [
		{ key: 'consumer', label: 'Used by' },
		{ key: 'action', label: 'What it did', width: '200px' },
		{ key: 'times', label: 'Times', width: '88px', align: 'end' },
		{ key: 'arrived', label: 'Arrived', width: '88px', align: 'end' },
		{ key: 'not', label: 'Did not arrive', width: '128px', align: 'end' },
		{ key: 'changed', label: 'Changed by a rule', width: '152px', align: 'end' },
		{ key: 'last', label: 'Last', width: '120px', align: 'end' }
	];
	const FAILURE_COLUMNS: DataTableColumn[] = [
		{ key: 'what', label: 'What happened', width: '220px' },
		{ key: 'times', label: 'Times', width: '80px', align: 'end' },
		{ key: 'last', label: 'Last', width: '120px' },
		{ key: 'message', label: 'Message' }
	];
</script>

{#snippet timeRow(row: {
	name: string;
	model: string;
	calls: number;
	answered: number;
	p50_ms: number | null;
	p95_ms: number | null;
})}
	<DataTableRow>
		<DataTableCell>
			{row.name}
			<div class="under" title={row.model}>{nameOf(row.model)}</div>
		</DataTableCell>
		<DataTableCell align="end" mono>
			{formatCount(row.calls)}
			{#if row.calls > row.answered}
				<div class="under">{formatCount(row.calls - row.answered)} failed</div>
			{/if}
		</DataTableCell>
		<DataTableCell align="end" mono>{formatMs(row.p50_ms)}</DataTableCell>
		<DataTableCell align="end" mono>{formatMs(row.p95_ms)}</DataTableCell>
		<DataTableCell class="time__bar">
			<TimeBar p50={row.p50_ms} p95={row.p95_ms} max={slowest} />
		</DataTableCell>
	</DataTableRow>
{/snippet}

{#snippet promptRow(row: PromptTimes)}
	<DataTableRow>
		<DataTableCell>{row.machine}</DataTableCell>
		<DataTableCell>
			{formatCount(row.in_time)} of {formatCount(row.prompts)} within 600 ms
			{#if row.half_reported > 0}
				<div class="under">{formatCount(row.half_reported)} timed only in part</div>
			{/if}
		</DataTableCell>
		<DataTableCell>
			{#if row.at_step === true}
				<span class="sr-only">no target</span>
			{:else if row.prompts < ENOUGH_PROMPTS}
				<span class="quiet">not enough prompts yet</span>
			{:else if row.in_time / row.prompts >= TARGET}
				<StatusMark icon={CircleCheck} label="Met" tone="success" />
			{:else}
				<StatusMark icon={CircleX} label="Not met" tone="danger" />
			{/if}
		</DataTableCell>
		<DataTableCell align="end" mono>{formatMs(row.p50_ms)}</DataTableCell>
		<DataTableCell align="end" mono>{formatMs(row.p95_ms)}</DataTableCell>
		<DataTableCell align="end" mono>{formatCount(row.skipped)}</DataTableCell>
		<DataTableCell align="end">{formatMoment(row.last_at)}</DataTableCell>
	</DataTableRow>
{/snippet}

{#snippet before()}
	{#if earlier !== null}
		<p class="before">
			Before: {nameOf(earlier.model)}, {formatMs(earlier.p50_ms)}, 95% within {formatMs(
				earlier.p95_ms
			)}
		</p>
	{/if}
{/snippet}

<PartRow columns="684fr 454fr">
	<Part title="What it decides">
		<Terms>
			{#if question}
				<dt>Question</dt>
				<dd class="question">{question}</dd>
			{/if}
			<dt>Answer used by</dt>
			<dd>{point.consumer ?? NO_VALUE}</dd>
			<dt>Without an answer</dt>
			<dd>{point.fallback ?? NO_VALUE}</dd>
			<dt>Proof needed</dt>
			<dd>{point.evidence ?? NO_VALUE}</dd>
			<dt>Measured by</dt>
			<dd>{point.metric ?? NO_VALUE}</dd>
			<dt>One case is</dt>
			<dd>{point.subject?.replaceAll(' × ', ', ') ?? NO_VALUE}</dd>
		</Terms>
	</Part>
	<Part title="Now in use">
		<Terms names="128px">
			<dt class="mode__name">Mode <TitleHint text={MODE_HELP} title="the mode" size={12} /></dt>
			<dd>
				{#if point.policy === undefined}
					{NO_VALUE}
				{:else if point.policy.source === 'setting'}
					<Select
						class="mode__select"
						aria-label="{point.label} mode"
						bind:value={mode}
						options={[...MODES]}
						disabled={saving}
						error={modeError === null ? null : `Could not save the mode: ${modeError}`}
						onchange={(event) => onMode?.(event.currentTarget.value as DecisionMode)}
					/>
				{:else}
					<span class="mode__fixed">{modeWord(point.policy.mode)}, set per fleet</span>
				{/if}
				{#each point.policy?.exceptions ?? [] as other, i (i)}
					<div class="under">
						{modeWord(other.mode)} in fleet {other.fleet}{other.worker
							? `, for ${other.worker}`
							: ''}
					</div>
				{/each}
			</dd>
			<dt>Set in</dt>
			<dd>
				{#if point.policy === undefined}
					{NO_VALUE}
				{:else}
					{point.policy.source === 'setting' ? 'settings' : "the fleet's definition"}
					{#if point.policy.reason}
						<div class="under">{point.policy.reason}</div>
					{/if}
				{/if}
			</dd>
			<dt>Answered by</dt>
			<dd>
				{#if by === undefined}
					{NO_VALUE}
				{:else if by === null}
					nothing yet
				{:else if by.kind === 'learned'}
					<a class="link" href={pointHref(point.point, { days, tab: 'learning' })}>learned model</a>
				{:else}
					{by.kind === 'rule' ? 'rule in code' : by.name}
				{/if}
				{#if by && point.answering_since}
					<div class="under">since {formatMoment(point.answering_since)}</div>
				{/if}
				{#if by?.kind === 'model' && learned > 0}
					<div class="under">
						<a class="link" href={pointHref(point.point, { days, tab: 'learning' })}>
							A learned model answers {counted(learned, 'of the questions', 'of the questions')}
						</a>
					</div>
				{/if}
			</dd>
			<dt>Question version</dt>
			<dd>
				{#each point.variants ?? [] as variant (variant)}
					<div>
						<a class="link" href={pointHref(point.point, { days, tab: 'questions' })}>{variant}</a>
					</div>
				{:else}
					{NO_VALUE}
				{/each}
			</dd>
		</Terms>
	</Part>
</PartRow>

<Part title="From question to result">
	<ol class="steps">
		{#each steps as step (step.name)}
			<li>
				<span class="steps__name">{step.name}</span>
				<span class="steps__count" data-none={step.count === 0 ? '' : undefined}>
					{typeof step.count === 'number' ? formatCount(step.count) : NO_VALUE}
				</span>
				<span>
					{#if typeof step.count === 'number'}
						<ShareBar segments={[{ value: step.count, tone: 'info' }]} max={most} />
					{/if}
				</span>
				<span class="steps__note">{step.note}</span>
			</li>
		{/each}
	</ol>
</Part>

<Part title="What was done with the answers">
	{#if (point.uses ?? []).length > 0}
		<DataTable label="What was done with the answers" columns={USE_COLUMNS}>
			<tbody>
				{#each point.uses as use (`${use.consumer}/${use.action}`)}
					<DataTableRow>
						<DataTableCell>{use.consumer}</DataTableCell>
						<DataTableCell>{actionWords(use.action)}</DataTableCell>
						<DataTableCell align="end" mono>{formatCount(use.recorded)}</DataTableCell>
						<DataTableCell align="end" mono>{formatCount(use.delivered)}</DataTableCell>
						<DataTableCell align="end" mono>{formatCount(use.not_delivered)}</DataTableCell>
						<DataTableCell align="end" mono>{formatCount(use.overridden)}</DataTableCell>
						<DataTableCell align="end">{formatMoment(use.last_at)}</DataTableCell>
					</DataTableRow>
				{/each}
			</tbody>
		</DataTable>
	{:else}
		<p class="quiet">
			{point.uses === undefined ? NO_VALUE : 'No use of an answer is recorded for this point yet.'}
		</p>
	{/if}
</Part>

{#if noCalls}
	<Part title="Time">
		<p class="quiet">
			{#if point.last_asked_at}
				No calls in the last {windowLabel(days)}. Last asked {formatDay(point.last_asked_at, now)}.
			{:else if (volume?.by_rule ?? 0) > 0}
				A rule in code settles this point, so no model is asked.
			{:else if (volume?.by_fit ?? 0) > 0}
				A learned model answers this point, so no other model is asked.
			{:else}
				mike has not reached this point yet.
			{/if}
		</p>
		{@render before()}
	</Part>
{:else}
	<PartRow>
		<Part title="Time by version" help={TIME_HELP}>
			{#if versions.length > 0}
				<DataTable label="Time by version" columns={VERSION_COLUMNS} class="time">
					<tbody>
						{#each versions as row (`${row.question_set}/${row.model}`)}
							{@render timeRow({ ...row, name: versionName(point.point, row.question_set) })}
						{/each}
					</tbody>
				</DataTable>
				{@render before()}
			{:else}
				<p class="quiet">{point.versions === undefined ? NO_VALUE : 'No calls in this window.'}</p>
			{/if}
		</Part>
		<Part title="Time by machine" help={TIME_HELP}>
			{#if machines.length > 0}
				<DataTable label="Time by machine" columns={MACHINE_COLUMNS} class="time">
					<tbody>
						{#each machines as row (`${row.machine}/${row.model}`)}
							{@render timeRow({ ...row, name: row.machine })}
						{/each}
					</tbody>
				</DataTable>
			{:else}
				<p class="quiet">
					{point.machines === undefined ? NO_VALUE : 'No machine is recorded for these calls.'}
				</p>
			{/if}
		</Part>
	</PartRow>
{/if}

{#if point.point === 'lesson_supply'}
	<Part
		title="Prompts answered in time"
		help="The last 100 prompts of each machine in this window, with failed and empty ones. The target is 95 of 100 within 600 ms on each machine. Calls after a tool step are counted apart and have no target."
	>
		{#if prompts.length > 0}
			<DataTable label="Prompts answered in time" columns={PROMPT_COLUMNS}>
				<tbody>
					{#each atPrompt as row (row.machine)}
						{@render promptRow(row)}
					{:else}
						<DataTableRow>
							<DataTableCell colspan={PROMPT_COLUMNS.length} tone="quiet">
								No prompt has been timed yet.
							</DataTableCell>
						</DataTableRow>
					{/each}
				</tbody>
				{#if atStep.length > 0}
					<tbody>
						<DataTableGroupRow colspan={PROMPT_COLUMNS.length} label="After a tool step" />
						{#each atStep as row (row.machine)}{@render promptRow(row)}{/each}
					</tbody>
				{/if}
			</DataTable>
		{:else}
			<p class="quiet">
				{point.prompt_times === undefined ? NO_VALUE : 'No prompt has been timed yet.'}
			</p>
		{/if}
	</Part>
{/if}

{#if point.point === 'lesson_supply' && held}
	<Part
		title="Held lessons that were sent anyway"
		help="mike sends a small share of the lessons it would hold back, by chance, to see whether holding them was right. The last {HELD_DAYS} days, whatever the window above."
	>
		<HeldLessons comparisons={held} />
	</Part>
{/if}

{#if (point.failures ?? []).length > 0}
	<Part title="Calls without an answer">
		<DataTable label="Calls without an answer" columns={FAILURE_COLUMNS}>
			<tbody>
				{#each point.failures as failure, i (i)}
					<DataTableRow>
						<DataTableCell>{outcomeWords(failure.outcome)}</DataTableCell>
						<DataTableCell align="end" mono>{formatCount(failure.count)}</DataTableCell>
						<DataTableCell>{formatMoment(failure.last_at)}</DataTableCell>
						<DataTableCell mono>{failure.error ?? ''}</DataTableCell>
					</DataTableRow>
				{/each}
			</tbody>
		</DataTable>
	</Part>
{/if}

{#if lines.length > 0}
	<Part
		title="By week"
		id="weeks"
		flush
		help="Each column is a week, named by its Monday. The last one is the week so far."
	>
		<DecisionWeeks {weeks} {lines} />
	</Part>
{/if}

<style>
	.question {
		font-size: var(--text-md);
	}
	.mode__name {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		height: var(--control-h);
	}
	dd :global(.mode__select .sel__frame) {
		width: 140px;
	}
	/* The line for a refusal is kept free, and takes no more than its own height from the rows below. */
	dd :global(.mode__select) {
		margin-bottom: calc(-1 * var(--space-2));
	}
	.under {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.before {
		padding-top: var(--space-3);
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.quiet {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.link {
		color: var(--interactive-active-fg);
		text-decoration: none;
	}
	.link:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.steps {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.steps > li {
		display: grid;
		grid-template-columns: 128px 72px 420px minmax(0, 1fr);
		align-items: center;
		column-gap: var(--space-4);
		min-height: 32px;
		font-size: var(--text-sm);
	}
	.steps__name {
		color: var(--text-2);
	}
	.steps__count {
		color: var(--text-1);
		font-size: var(--text-md);
		font-variant-numeric: tabular-nums lining-nums;
		text-align: right;
	}
	.steps__count[data-none] {
		color: var(--text-3);
	}
	.steps__note {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	:global(.time .time__bar) {
		vertical-align: middle;
	}
</style>
