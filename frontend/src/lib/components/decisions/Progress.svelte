<script lang="ts">
	import { untrack } from 'svelte';
	import type { Fit, PointDetail } from '$lib/api/decisions';
	import TitleHint from '$lib/components/shared/TitleHint.svelte';
	import { formatCount, NO_VALUE } from '$lib/decisions/format';
	import { rowKey } from '$lib/decisions/learning';
	import {
		barKind,
		casesOf,
		firstChoice,
		hasBars,
		hasCurve,
		measuredSteps,
		questionsOf,
		rowHeight,
		secondColumn,
		settled,
		sharedTerms,
		type BarKind,
		type ProgressQuestion
	} from '$lib/decisions/progress';
	import { helpOf } from '$lib/decisions/progressHelp';
	import { axisWord, counted, writerWord } from '$lib/decisions/words';
	import Part from './Part.svelte';
	import ProgressCurve from './ProgressCurve.svelte';
	import ProgressFigures from './ProgressFigures.svelte';
	import ProgressFits from './ProgressFits.svelte';
	import ProgressKey from './ProgressKey.svelte';
	import ProgressNeeds from './ProgressNeeds.svelte';

	/**
	 * How far a point is with learning, question by question: what it has of what a fit needs, how each
	 * fit did on newer cases, and whether more cases taught it anything. A question keeps its group and
	 * its place while the part is on the page; only its numbers change.
	 */
	interface Props {
		point: PointDetail;
		now?: number;
		/** Opens a fit in the table that has every number. */
		onOpenFit: (key: string) => void;
	}

	const { point, now = Date.now(), onOpenFit }: Props = $props();

	const opened = untrack(() => questionsOf(point));
	const width = secondColumn(opened.filter((question) => question.group === 'tested'));

	const known = $derived(point.fits !== undefined);
	const questions = $derived(settled(opened, questionsOf(point)));
	const inGroup = (group: ProgressQuestion['group']) =>
		questions.filter((question) => question.group === group);
	const tested = $derived(inGroup('tested'));
	const few = $derived(inGroup('few'));
	const none = $derived(inGroup('none'));

	let choices = $state<Record<string, string>>(
		Object.fromEntries(
			opened.flatMap(({ key, fits }) => {
				const first = firstChoice(fits);
				return first ? [[key, rowKey(first)]] : [];
			})
		)
	);
	const shownFit = ({ key, group, fits }: ProgressQuestion): Fit | undefined =>
		group === 'few'
			? fits.at(-1)
			: (fits.find((fit) => rowKey(fit) === choices[key]) ?? firstChoice(fits));

	const selected = $derived(point.learned?.selected);
	/** A mike from before the curves. Its questions stand two beside each other, in the room of the curves. */
	const older = $derived(
		tested.length > 0 && tested.every(({ fits }) => fits.every((fit) => fit.curve === undefined))
	);
	/** The column keeps the width it had when the part was opened, and one fit left no room for these words. */
	const underTime = $derived(
		width < 170 || !tested.some(({ fits }) => fits.length > 1)
			? null
			: tested.some(({ fits }) => hasBars(fits))
				? 'each fit on newer cases'
				: 'newest first'
	);
	const isPlotted = (fit: Fit | undefined) => measuredSteps(fit?.curve ?? []).length > 0;

	const BARS: readonly { kind: 'before' | BarKind; word: string }[] = [
		{ kind: 'before', word: 'Before' },
		{ kind: 'chosen', word: 'After, chosen' },
		{ kind: 'past', word: 'After, no longer chosen' },
		{ kind: 'not_chosen', word: 'After, not chosen' },
		{ kind: 'few', word: 'Too few cases' },
		{ kind: 'none', word: 'Nothing to compare' }
	];
	const legend = $derived.by(() => {
		const drawn = tested.flatMap(({ fits }) =>
			hasBars(fits) ? fits.map((fit) => barKind(fit, selected)) : []
		);
		const compares = drawn.some((kind) => kind !== 'few' && kind !== 'none');
		return BARS.filter(({ kind }) => (kind === 'before' ? compares : drawn.includes(kind)));
	});

	const toLearn = $derived(casesOf(point, 'fit'));
	const toTest = $derived(casesOf(point, 'test_only') ?? 0);
	/** Lessons keep their cases apart, and count them in the terms of a fit. */
	const noCases = $derived(
		toLearn === 0 &&
			point.fits?.length === 0 &&
			!none.some(({ needs }) => needs.some((need) => (need.have ?? 0) > 0))
	);
	const origins = $derived.by(() => {
		const found = new Map(
			(point.sources ?? [])
				.filter((source) => source.role === 'fit')
				.map((source) => [`${source.source}/${source.writer}`, source])
		);
		return [...found.values()];
	});
	const isCounted = ({ cases, needs }: ProgressQuestion) =>
		cases !== null && !noCases && (cases > 0 || !needs.some((need) => (need.have ?? 0) > 0));
	const casesText = (cases: number | null) => `${counted(cases ?? 0, 'case')} to learn from`;
	const oneVariant = (row: ProgressQuestion[]) =>
		new Set(row.map((question) => question.variant)).size === 1;

	const help = $derived(helpOf(point.fits ?? []));
</script>

{#snippet head(title: string, hint: string | null, under: string | null)}
	<div class="head">
		<span class="panel-subhd head__title">
			{title}{#if hint !== null}<TitleHint text={hint} {title} size={11} />{/if}
		</span>
		{#if under !== null}<span class="head__under">{under}</span>{/if}
	</div>
{/snippet}

{#snippet numberHeads()}
	<div class="numbers">
		{@render head('Sessions', help.sessions, null)}
		{@render head('Cases', null, null)}
		{@render head('Right', null, null)}
		{@render head('Same answer', help.same, null)}
		{@render head('Log loss', help.loss, null)}
	</div>
{/snippet}

{#snippet legendKeys()}
	<ul class="legend" aria-label="Bars over time">
		{#each legend as { kind, word } (kind)}
			<li><ProgressKey {kind} />{word}</li>
		{/each}
	</ul>
{/snippet}

{#snippet origin()}
	<div class="lines">
		<p class="lines__first">
			{casesText(0)}{toTest > 0 ? `, ${formatCount(toTest)} only for testing` : ''}.
		</p>
		{#if point.sources !== undefined}
			{#if origins.length > 0}
				<p>
					<a href="#sources">
						Cases can come from {#each origins as source, i (i)}{i === 0
								? ''
								: i === origins.length - 1
									? ' and '
									: ', '}<span class="lines__name">{source.source}</span> ({writerWord(
								source.writer
							)}){/each}.
					</a>
				</p>
			{:else}
				<p>No source of this point may train a model.</p>
			{/if}
		{/if}
		{#if point.evidence}<p>Proof needed: {point.evidence}</p>{/if}
	</div>
{/snippet}

{#snippet questionName(question: ProgressQuestion, variant = true)}
	<p class="question__name">{axisWord(question.axis)}</p>
	{#if variant && question.variant}<p class="quiet">{question.variant}</p>{/if}
	{#if isCounted(question)}<p class="question__count">{casesText(question.cases)}</p>{/if}
{/snippet}

<Part title="Progress" help={help.part} actions={legend.length > 0 ? legendKeys : undefined}>
	<div class="progress" data-slot="progress">
		{#if !known}
			<p class="quiet">{NO_VALUE}</p>
		{:else}
			{#if tested.length > 0}
				{@const curves = tested.some(({ fits }) => fits.some(isPlotted))}
				<div
					class="group"
					role="group"
					data-group="tested"
					data-pairs={older ? '' : undefined}
					style:--second="{width}px"
					aria-label="Tested"
				>
					<div class="question question--heads">
						<div class="panel-subhd head__group">Tested</div>
						{@render head('Over time', help.time, underTime)}
						{#if !older}
							<div class="third">
								{@render head('Learning curve', help.curve, 'the model by itself')}
								{#if curves}{@render numberHeads()}{/if}
							</div>
						{/if}
					</div>
					{#if older && tested.length > 1}
						<div class="question question--heads" aria-hidden="true">
							<div></div>
							{@render head('Over time', null, underTime)}
						</div>
					{/if}
					{#each tested as question (question.key)}
						{@const fit = shownFit(question)}
						{#if fit}
							<div
								class="question question--tested"
								data-question={question.key}
								style:--tallest="{rowHeight(question.fits)}px"
							>
								<ProgressFigures {question} {fit} {now} {selected} {onOpenFit} />
								<ProgressFits
									fits={question.fits}
									{width}
									chosen={rowKey(fit)}
									name={axisWord(question.axis)}
									{now}
									{selected}
									onChoose={(key) => (choices[question.key] = key)}
								/>
								{#if !older}
									<ProgressCurve {fit} name={axisWord(question.axis)} {selected} labelled />
								{/if}
							</div>
						{/if}
					{/each}
					{#if older}
						<p class="group__note">Learning curves need a newer version of mike.</p>
					{/if}
				</div>
			{/if}

			{#if few.length > 0}
				{@const previews = few.some((question) => hasCurve(shownFit(question)))}
				{@const plotted = few.some((question) => isPlotted(shownFit(question)))}
				<div class="group" role="group" data-group="few" aria-label="Too few cases">
					<div class="question question--heads">
						<div class="panel-subhd head__group">Too few cases</div>
						{@render head('What it has', help.has, null)}
						{#if previews}
							<div class="third">
								{@render head('Preview', help.preview, 'no model made')}
								{#if plotted}{@render numberHeads()}{/if}
							</div>
						{/if}
					</div>
					{#each few as question (question.key)}
						{@const fit = shownFit(question)}
						{#if fit}
							{@const preview = hasCurve(fit)}
							<div
								class="question"
								data-question={question.key}
								data-wide={preview ? undefined : ''}
							>
								<ProgressFigures {question} {fit} {now} {onOpenFit} />
								<ProgressNeeds
									needs={question.needs}
									fitted
									layout={preview ? 'stack' : 'row'}
									onMore={() => onOpenFit(rowKey(fit))}
								/>
								{#if preview}<ProgressCurve {fit} name={axisWord(question.axis)} />{/if}
							</div>
						{/if}
					{/each}
				</div>
			{/if}

			{#if none.length > 0}
				{@const rows = sharedTerms(none)}
				<div class="group" role="group" data-group="none" aria-label="No fit yet">
					<div class="question question--heads">
						<div class="panel-subhd head__group">No fit yet</div>
						{@render head('What a first fit needs', null, null)}
					</div>
					{#each rows as row, i (row[0]?.key)}
						<div class="question" data-wide data-question={row[0]?.key}>
							{#if row.length <= 3}
								<div class="names">
									{#each row as question (question.key)}
										<div>{@render questionName(question)}</div>
									{/each}
								</div>
							{:else}
								<div>
									<p class="question__name">{row.length} questions</p>
									{#if oneVariant(row) && row[0]?.variant}<p class="quiet">{row[0].variant}</p>{/if}
								</div>
							{/if}
							<div>
								<ProgressNeeds needs={row[0]?.needs ?? []} fitted={false} layout="row" />
								{#if row.length > 3}
									<ul class="many">
										{#each row as question (question.key)}
											<li>{@render questionName(question, !oneVariant(row))}</li>
										{/each}
									</ul>
								{/if}
								{#if noCases && i === rows.length - 1}
									<div class="after">{@render origin()}</div>
								{/if}
							</div>
						</div>
					{/each}
				</div>
			{:else if questions.length === 0}
				<div class="question question--alone" data-wide>
					<p class="question__name">No fit yet</p>
					{#if noCases}
						{@render origin()}
					{:else}
						<p class="lines__first">{toLearn === null ? NO_VALUE : `${casesText(toLearn)}.`}</p>
					{/if}
				</div>
			{/if}
		{/if}
	</div>
</Part>

<style>
	.progress {
		display: flex;
		flex-direction: column;
		gap: 22px;
	}
	.question {
		display: grid;
		grid-template-columns: 200px var(--second, 320px) minmax(0, 1fr);
		column-gap: var(--space-5);
		padding-block: 14px;
	}
	.question[data-wide] {
		grid-template-columns: 200px minmax(0, 1fr);
	}
	.question + .question {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.group[data-pairs] {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		column-gap: var(--space-5);
	}
	.group[data-pairs] > .question {
		grid-template-columns: minmax(0, 1fr) var(--second);
	}
	.group[data-pairs] > .question--heads {
		border-top: 0;
	}
	.group__note {
		grid-column: 1 / -1;
		padding-top: var(--space-3);
		border-top: var(--hairline) solid var(--border-subtle);
		color: var(--text-3);
		font-size: var(--text-sm);
		line-height: 18px;
	}
	/* As high as its tallest fit, so that neither choosing one nor a new one moves what is under it. */
	.question--tested {
		grid-template-rows: minmax(var(--tallest, 0px), auto);
	}
	.group:last-child > .question:last-child {
		padding-bottom: 0;
	}
	.question--heads {
		align-items: end;
		padding-block: 0 6px;
	}
	.question--alone {
		padding-block: 0;
	}
	.third {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 326px;
		align-items: end;
		gap: var(--space-2);
		min-width: 0;
	}
	.numbers {
		display: grid;
		grid-template-columns: 74px 46px 80px 74px 52px;
		align-items: end;
		text-align: right;
	}
	.head {
		min-width: 0;
		line-height: 13px;
	}
	.head__title {
		font-variant-numeric: lining-nums;
	}
	.head__title :global(.title-hint) {
		margin-left: var(--space-1);
		vertical-align: -1px;
	}
	.head__group {
		color: var(--text-1);
		line-height: 13px;
	}
	.head__under {
		display: block;
		color: var(--text-3);
		font-size: var(--text-xs);
		line-height: 16px;
		white-space: nowrap;
	}
	.legend {
		display: flex;
		align-items: center;
		gap: var(--space-4);
		margin: 0;
		padding: 0;
		color: var(--text-2);
		font-size: var(--text-xs);
		list-style: none;
	}
	.legend > li {
		display: flex;
		align-items: center;
		gap: 6px;
	}
	.names {
		display: flex;
		flex-direction: column;
		gap: 10px;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.question__name {
		margin: 0;
		color: var(--text-strong);
		font: inherit;
		font-size: var(--text-md);
		line-height: 18px;
	}
	.quiet {
		color: var(--text-3);
		font-size: var(--text-xs);
		line-height: 16px;
	}
	.question__count {
		color: var(--text-2);
		font-size: var(--text-xs);
		font-variant-numeric: lining-nums;
		line-height: 16px;
	}
	.many {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: 10px var(--space-5);
		margin: var(--space-4) 0 0;
		padding: 0;
		overflow-wrap: anywhere;
		list-style: none;
	}
	.after {
		margin-top: var(--space-4);
	}
	.lines {
		color: var(--text-3);
		font-size: var(--text-sm);
		line-height: 20px;
	}
	.lines__first {
		color: var(--text-1);
		font-size: var(--text-sm);
		font-variant-numeric: lining-nums;
		line-height: 20px;
	}
	.lines__name {
		color: var(--text-2);
	}
	.lines a {
		color: inherit;
		text-decoration: none;
	}
	.lines a:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.lines a:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
</style>
