<script lang="ts">
	import type { Fit, SelectedModel } from '$lib/api/decisions';
	import { wholePercent } from '$lib/components/ui/rate-cell';
	import { formatCount, NO_VALUE } from '$lib/decisions/format';
	import { sentence } from '$lib/decisions/learning';
	import {
		barToBeat,
		curveSentence,
		fixedAnswer,
		laterFate,
		leadOf,
		mayPrintShare,
		measuredSteps,
		resultOf,
		testedOf,
		testKindWords,
		testSizeWords,
		unmeasuredReasons
	} from '$lib/decisions/progress';
	import ProgressMarker from './ProgressMarker.svelte';

	/**
	 * How one fit learned from a quarter, half and all of its sessions, each time tested on the same
	 * cases: the plot, its numbers and what they come to. The grey area is the most that always giving
	 * one same answer gets right. Without a clear lead over it nothing here has the colour of a model.
	 */
	interface Props {
		fit: Fit;
		/** The question, to name the table of numbers. */
		name: string;
		/** Says beside the numbers that a preview made no model, where the heading does not. */
		labelled?: boolean;
		/** The models chosen now. The area under the line is filled only for one of them. */
		selected?: SelectedModel[];
	}

	const { fit, name, labelled = false, selected }: Props = $props();
	const uid = $props.id();

	const TOP = 14;
	const LEFT = 34;
	const RIGHT = 8;
	const HEIGHT = 104;
	const BOTTOM = 34;
	/** A sentence under this many letters is not broken over two lines. */
	const SHORT = 40;
	/** From this many test cases the total has no room in the table. It stands in the sentence. */
	const WIDE_TEST = 1000;
	/** Of a digit of the axis, to keep two numbers of sessions apart. */
	const DIGIT = 6.6;

	const steps = $derived(fit.curve ?? []);
	const measured = $derived(measuredSteps(steps));
	const last = $derived(measured.at(-1));
	const result = $derived(resultOf(fit));
	const tested = $derived(testedOf(fit));
	const bar = $derived(barToBeat(steps));
	const best = $derived(bar?.highest ? bar.right : null);
	const lead = $derived(leadOf(steps));
	const current = $derived(resultOf(fit) === 'chosen' && laterFate(fit, selected) === null);
	const reasons = $derived(unmeasuredReasons(steps));
	const size = $derived(testSizeWords(tested.kind, last?.tested_groups));
	const isMeasured = (percent: number) => measured.some((step) => step.percent === percent);

	let width = $state(196);
	let marked = $state<number | null>(null);

	const plot = $derived(Math.max(80, width - LEFT - RIGHT));
	const most = $derived(Math.max(1, ...steps.map((step) => step.groups)));
	const cases = $derived(last?.tested ?? 1);
	const x = (groups: number) => (plot * groups) / most;
	const y = (right: number, of = cases) => HEIGHT - (HEIGHT * right) / of;

	const line = $derived(measured.map((s) => `${x(s.groups)},${y(s.right, s.tested)}`).join('L'));
	const wash = $derived(
		measured.length > 1 ? `M${x(measured[0]?.groups ?? 0)},${HEIGHT}L${line}V${HEIGHT}z` : ''
	);
	/** Each number of sessions that has room beside the one at its right. */
	const places = $derived.by(() => {
		const shown: { at: number; text: string; end: boolean }[] = [];
		let limit = Infinity;
		for (const [i, step] of [...steps].reverse().entries()) {
			const text = formatCount(step.groups);
			const wide = text.length * DIGIT;
			const at = x(step.groups);
			const [from, to] = i === 0 ? [at + 6 - wide, at + 6] : [at - wide / 2, at + wide / 2];
			if (i > 0 && (to + 6 > limit || at + 24 > (shown.at(-1)?.at ?? Infinity))) continue;
			shown.push({ at, text, end: i === 0 });
			limit = from;
		}
		return shown;
	});
</script>

{#if measured.length === 0}
	<p class="nothing" data-slot="progress-curve">
		{#if fit.curve === undefined}
			{NO_VALUE}
		{:else if steps.length === 0}
			No curve was recorded for this fit.
		{:else}
			{reasons.map((reason) => sentence(reason.why)).join(' ')}
		{/if}
	</p>
{:else}
	<div
		class="curve"
		data-slot="progress-curve"
		data-result={result}
		data-lead={lead}
		data-kind={tested.kind}
	>
		<div class="curve__both">
			<div class="curve__plot" bind:clientWidth={width}>
				<svg width={LEFT + plot + RIGHT} height={TOP + HEIGHT + BOTTOM} aria-hidden="true">
					<g transform="translate({LEFT},{TOP})">
						{#if best !== null}
							<rect
								class="area"
								data-part="same"
								y={y(best)}
								width={plot}
								height={HEIGHT - y(best)}
							/>
						{/if}
						{#each [0, 50, 100] as percent (percent)}
							{@const at = y(percent, 100)}
							<line class="grid" x2={plot} y1={at} y2={at} />
							<text x="-8" y={at + 4} text-anchor="end">{percent}%</text>
						{/each}
						{#if best !== null}
							<line class="edge-line" x2={plot} y1={y(best)} y2={y(best)} />
							<text x="4" y={best / cases < 0.2 ? y(best) - 6 : HEIGHT - 7}>
								always the same answer
							</text>
							{#if current && lead === 'clear'}
								<clipPath id="{uid}-above">
									<rect width={plot} height={y(best)} />
								</clipPath>
								<path class="wash" data-part="wash" clip-path="url(#{uid}-above)" d={wash} />
							{/if}
						{/if}
						{#if measured.length > 1}<path class="line" d="M{line}" />{/if}
						{#each steps as step (step.percent)}
							{@const at = x(step.groups)}
							{#if !isMeasured(step.percent)}
								<line
									class="missing"
									data-part="missing"
									x1={at}
									x2={at}
									y1={HEIGHT - 4}
									y2={HEIGHT + 4}
								/>
							{/if}
						{/each}
						{#each measured as step (step.percent)}
							{@const [at, height] = [x(step.groups), y(step.right, step.tested)]}
							<ProgressMarker
								kind={tested.kind}
								x={at}
								y={height}
								marked={marked === step.percent}
							/>
							<!-- The table beside it marks the same step for readers without a pointer. -->
							<circle
								class="reach"
								role="presentation"
								cx={at}
								cy={height}
								r="13"
								onpointerenter={() => (marked = step.percent)}
								onpointerleave={() => (marked = null)}
							/>
						{/each}
						{#if last && mayPrintShare(tested.kind, last.tested)}
							<text
								class="share"
								data-part="share"
								x={x(last.groups) + 6}
								y={y(last.right, last.tested) - 10}
								text-anchor="end"
							>
								{wholePercent(last.right, last.tested)}%
							</text>
						{/if}
						{#each places as place (place.at)}
							<text
								x={place.at + (place.end ? 6 : 0)}
								y={HEIGHT + 16}
								text-anchor={place.end ? 'end' : 'middle'}
							>
								{place.text}
							</text>
						{/each}
						<text x={plot} y={HEIGHT + 30} text-anchor="end">sessions learned from</text>
					</g>
				</svg>
			</div>
			<div class="curve__numbers">
				{#if labelled && result === 'preview'}<p class="curve__preview">
						Preview, no model made
					</p>{/if}
				<table aria-label="{result === 'preview' ? 'Preview' : 'Learning curve'} of {name}">
					<colgroup>
						{#each [32, 42, 46, 80, 74, 52] as column, i (i)}<col style:width="{column}px" />{/each}
					</colgroup>
					<thead class="sr-only">
						<tr>
							{#each ['Share of the sessions', 'Sessions', 'Cases', 'Right', 'Same answer', 'Log loss'] as head (head)}
								<th scope="col">{head}</th>
							{/each}
						</tr>
					</thead>
					<tbody>
						{#each steps as step (step.percent)}
							{@const known = isMeasured(step.percent)}
							{@const same = fixedAnswer(step)}
							<tr
								data-marked={marked === step.percent ? '' : undefined}
								onpointerenter={() => (marked = step.percent)}
								onpointerleave={() => (marked = null)}
							>
								<td class="quiet part-of">{step.percent}%</td>
								<td>{formatCount(step.groups)}</td>
								<td>{formatCount(step.cases)}</td>
								<td>
									{#if known}
										{formatCount(step.right ?? 0)}{(step.tested ?? 0) < WIDE_TEST
											? ` of ${formatCount(step.tested ?? 0)}`
											: ''}
									{:else}
										<span class="quiet">too few</span>
									{/if}
								</td>
								<td class="quiet">{same === null ? '' : formatCount(same)}</td>
								<td>{known ? (step.log_loss?.toFixed(2) ?? NO_VALUE) : ''}</td>
							</tr>
						{/each}
					</tbody>
				</table>
				<div class="kind" data-part="kind">
					<svg width="14" height="14" viewBox="-7 -7 14 14" aria-hidden="true">
						<ProgressMarker kind={tested.kind} x={0} y={0} />
					</svg>
					<div>
						<p class="kind__words">{testKindWords(tested)}</p>
						{#if tested.kind !== 'unknown'}
							<div class="kind__bar" aria-hidden="true">
								{#if tested.kind !== 'lessons' && tested.whole > 0}
									<span class="kind__whole" style:flex-grow={tested.whole}></span>
								{/if}
								{#if tested.kind === 'lessons' || tested.part > 0}
									<span class="kind__part" style:flex-grow={Math.max(1, tested.part)}></span>
								{/if}
							</div>
						{/if}
						{#if size !== null}<p>{size}</p>{/if}
						{#each reasons as reason (reason.why)}<p>{reason.of}: {reason.why}</p>{/each}
					</div>
				</div>
			</div>
		</div>
		<p class="curve__says">
			{#each (curveSentence(steps, tested.kind) ?? '').split(/(?<=\.) /) as said, i (i)}
				{i === 0 ? '' : ' '}<span data-short={said.length < SHORT ? '' : undefined}>{said}</span>
			{/each}
		</p>
	</div>
{/if}

<style>
	.nothing {
		color: var(--text-3);
		font-size: var(--text-sm);
		line-height: 18px;
	}
	/* Only a model that is clearly above the grey area has the colour of one. */
	.curve {
		--ink: var(--text-2);
	}
	.curve[data-lead='clear']:not([data-result='preview']) {
		--ink: var(--data-teal-fg);
	}
	.curve__both {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 326px;
		gap: var(--space-2);
	}
	.curve__plot {
		min-width: 0;
	}
	svg {
		display: block;
		overflow: visible;
		color: var(--ink);
	}
	text {
		fill: var(--text-3);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		font-variant-numeric: tabular-nums;
		pointer-events: none;
	}
	.share {
		paint-order: stroke;
		stroke: var(--surface-card);
		stroke-width: 4px;
		fill: var(--text-2);
		font-weight: var(--weight-display);
	}
	.curve[data-lead='clear'] .share {
		fill: var(--text-1);
	}
	.area {
		fill: var(--surface-3);
	}
	.grid {
		stroke: var(--border-subtle);
		shape-rendering: crispEdges;
	}
	.edge-line {
		stroke: var(--border-strong);
		shape-rendering: crispEdges;
	}
	.missing {
		stroke: var(--text-3);
	}
	.wash {
		fill: var(--ink);
		opacity: 0.16;
	}
	.line {
		fill: none;
		stroke: var(--ink);
		stroke-width: 2;
		stroke-linejoin: round;
	}
	.reach {
		fill: transparent;
	}
	.curve__preview {
		margin-bottom: 2px;
		color: var(--text-1);
		font-size: var(--text-xs);
		line-height: 16px;
	}
	table {
		width: 326px;
		margin-top: var(--space-1);
		border-collapse: collapse;
		table-layout: fixed;
		font-size: var(--text-sm);
		font-variant-numeric: tabular-nums lining-nums;
	}
	td {
		height: 22px;
		padding: 0;
		color: var(--text-1);
		text-align: right;
		white-space: nowrap;
	}
	tr[data-marked] {
		background: var(--surface-2);
	}
	td.quiet,
	.quiet {
		color: var(--text-3);
	}
	td.part-of {
		font-size: var(--text-xs);
	}
	.kind {
		display: grid;
		grid-template-columns: 14px minmax(0, 1fr);
		gap: 6px;
		margin-top: var(--space-2);
		color: var(--text-3);
		font-size: var(--text-xs);
		line-height: 16px;
	}
	.kind > svg {
		margin-top: 1px;
	}
	.kind__words {
		color: var(--text-1);
	}
	.kind__bar {
		display: flex;
		gap: 2px;
		width: 160px;
		height: 4px;
		margin-block: 3px 4px;
	}
	.kind__bar > span {
		flex-basis: 0;
		min-width: 4px;
	}
	.kind__whole {
		background: var(--ink);
	}
	.kind__part {
		background: repeating-linear-gradient(135deg, var(--ink) 0 2px, transparent 2px 4px);
	}
	.curve__says {
		margin-top: var(--space-2);
		color: var(--text-1);
		font-size: var(--text-sm);
		line-height: 18px;
		text-wrap: balance;
	}
	.curve__says > [data-short] {
		white-space: nowrap;
	}
</style>
