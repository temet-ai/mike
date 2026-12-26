<script lang="ts">
	import type { Attachment } from 'svelte/attachments';
	import type { Fit, SelectedModel } from '$lib/api/decisions';
	import * as TooltipUI from '$lib/components/ui/tooltip';
	import { capital, formatCount, formatDay, formatMoment } from '$lib/decisions/format';
	import { fitDifference, rowKey } from '$lib/decisions/learning';
	import {
		barKind,
		comparison,
		fitName,
		hasBars,
		laterFate,
		listed,
		resultOf,
		shareWords,
		uncompared
	} from '$lib/decisions/progress';
	import { counted } from '$lib/decisions/words';
	import ProgressResult from './ProgressResult.svelte';

	/**
	 * Every fit of one question, to choose from: a pair of bars for each, before and after on the same
	 * newer cases, or a list of dates and results for a model that is never compared that way.
	 */
	interface Props {
		/** Oldest first. */
		fits: Fit[];
		/** Of the whole chart, axis included. */
		width: number;
		/** The key of the fit that is shown beside this. */
		chosen: string;
		/** The question. */
		name: string;
		now?: number;
		/** The models chosen now, to say of an earlier one that it was replaced. */
		selected?: SelectedModel[];
		onChoose: (key: string) => void;
	}

	const { fits, width, chosen, name, now = Date.now(), selected, onChoose }: Props = $props();
	const uid = $props.id();

	const TOP = 14;
	const LEFT = 34;
	const HEIGHT = 104;
	const BOTTOM = 34;
	const SLOT = { most: 59, least: 20, wide: 50 };

	const bars = $derived(hasBars(fits));
	const plot = $derived(width - LEFT);
	const scrolls = $derived(SLOT.least * fits.length > plot);
	/** Where they do not all fit, a whole number of them does, so that none is cut at rest. */
	const slot = $derived(
		scrolls ? plot / Math.floor(plot / SLOT.least) : Math.min(SLOT.most, plot / fits.length)
	);
	const wide = $derived(slot >= SLOT.wide);
	const bar = $derived(Math.min(20, (slot - 7) / 2));
	const full = $derived(scrolls ? slot * fits.length : plot);
	const every = $derived(Math.ceil(SLOT.wide / slot));

	/** The list keeps the fit it was opened with, so that choosing another one moves no row. */
	let kept = $state.raw<string | null>(null);
	const rows = $derived(listed(fits, [kept ?? chosen, chosen]));

	const heightOf = ({ right, total }: { right: number; total: number }) =>
		Math.max(2, (HEIGHT * right) / total);
	const hasDay = (i: number) =>
		(fits.length - 1 - i) % every === 0 && (!scrolls || (i + 0.5) * slot > 22);

	function choose(key: string): void {
		kept ??= chosen;
		onChoose(key);
	}

	const STEPS: Partial<Record<string, number>> = {
		ArrowLeft: -1,
		ArrowUp: -1,
		ArrowRight: 1,
		ArrowDown: 1
	};
	function move(event: KeyboardEvent & { currentTarget: HTMLElement }): void {
		const all = [...event.currentTarget.querySelectorAll<HTMLElement>('button')];
		const at = all.indexOf(event.target as HTMLElement);
		const step = STEPS[event.key];
		const to = event.key === 'Home' ? 0 : event.key === 'End' ? all.length - 1 : at + (step ?? NaN);
		if (at === -1 || Number.isNaN(to)) return;
		event.preventDefault();
		const next = all[Math.min(all.length - 1, Math.max(0, to))];
		next?.focus();
		next?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
	}

	/** The newest fits are what the chart opens on. */
	const atTheEnd: Attachment<HTMLElement> = (node) => {
		node.scrollLeft = node.scrollWidth;
	};
</script>

{#snippet hover(fit: Fit)}
	{@const both = resultOf(fit) === 'preview' ? null : comparison(fit)}
	{@const missing = uncompared(fit)}
	<div class="tip" data-slot="progress-tip">
		<p class="tip__when">{formatMoment(fit.at)}</p>
		<ProgressResult {fit} later={laterFate(fit, selected)} />
		{#if both !== null}
			{#each [['before', both.before], ['after', both.after]] as const as [word, share] (word)}
				{@const said = shareWords(share)}
				<p class="tip__share">
					<span class="tip__key" data-bar={word === 'before' ? 'before' : resultOf(fit)}></span>
					<strong>{said.main}</strong>
					{said.cases ?? ''}
					{word}
				</p>
			{/each}
			<p>{fitDifference(fit)}</p>
			{#if missing > 0}
				<p>{counted(missing, 'more case', 'more cases')} had no answer to compare</p>
			{/if}
		{:else if fit.reason}
			<p>{capital(fit.reason)}</p>
		{/if}
	</div>
{/snippet}

{#snippet choice(fit: Fit, kind: 'slot' | 'row')}
	{@const key = rowKey(fit)}
	<TooltipUI.Root>
		<TooltipUI.Trigger>
			{#snippet child({ props }: { props: Record<string, unknown> })}
				<button
					{...props}
					type="button"
					class="choice choice--{kind}"
					data-fit-choice={key}
					aria-pressed={key === chosen}
					aria-label={fitName(fit)}
					tabindex={key === chosen ? 0 : -1}
					style:width={kind === 'slot' ? `${slot}px` : undefined}
					onclick={() => choose(key)}
				>
					{#if kind === 'row'}
						<span>{formatMoment(fit.at)}</span>
						<ProgressResult {fit} />
					{/if}
				</button>
			{/snippet}
		</TooltipUI.Trigger>
		<TooltipUI.Content side={kind === 'slot' ? 'top' : 'right'}>
			{@render hover(fit)}
		</TooltipUI.Content>
	</TooltipUI.Root>
{/snippet}

{#if bars}
	<div class="time" data-slot="progress-fits" style:width="{width}px">
		<svg class="axis" width={LEFT} height={TOP + HEIGHT + BOTTOM} aria-hidden="true">
			{#each [0, 50, 100] as percent (percent)}
				<text x={LEFT - 8} y={TOP + HEIGHT - (HEIGHT * percent) / 100 + 4} text-anchor="end">
					{percent}%
				</text>
			{/each}
		</svg>
		<div class="time__plot" data-scrolls={scrolls ? '' : undefined} {@attach atTheEnd}>
			<div class="time__inner" style:width="{full}px">
				<!-- svelte-ignore a11y_no_noninteractive_element_interactions (the arrow keys move between its buttons) -->
				<div
					class="time__slots"
					role="group"
					aria-label="Fits of {name}, oldest first"
					onkeydown={move}
				>
					{#each fits as fit (rowKey(fit))}{@render choice(fit, 'slot')}{/each}
				</div>
				<svg class="bars" width={full} height={TOP + HEIGHT + BOTTOM} aria-hidden="true">
					<defs>
						<pattern
							id="{uid}-hatch"
							width="5"
							height="5"
							patternUnits="userSpaceOnUse"
							patternTransform="rotate(45)"
						>
							<rect class="hatch" width="2" height="5" />
						</pattern>
					</defs>
					<g transform="translate(0,{TOP})">
						{#each [0, 50, 100] as percent (percent)}
							{@const at = HEIGHT - (HEIGHT * percent) / 100}
							<line class="grid" x2={full} y1={at} y2={at} />
						{/each}
						{#each fits as fit, i (rowKey(fit))}
							{@const middle = (i + 0.5) * slot}
							{@const kind = barKind(fit)}
							{@const both = comparison(fit)}
							{@const newest = i === fits.length - 1}
							<g data-bar={kind}>
								{#if kind === 'few' || kind === 'none'}
									<rect
										class={kind}
										x={middle - bar - 0.5}
										y={HEIGHT - 13.5}
										width={2 * bar + 1}
										height="13"
										fill={kind === 'none' ? `url(#${uid}-hatch)` : 'none'}
									/>
								{:else if both !== null}
									{@const [before, after] = [heightOf(both.before), heightOf(both.after)]}
									<rect
										class="before"
										x={middle - bar - 1}
										y={HEIGHT - before}
										width={bar}
										height={before}
									/>
									{#if kind === 'chosen'}
										<path
											class="after"
											d="M{middle + 1},{HEIGHT}v{2 - after}q0,-2 2,-2h{bar - 4}q2,0 2,2v{after -
												2}z"
										/>
									{:else}
										<rect
											class="after after--open"
											x={middle + 2}
											y={HEIGHT - after + 1}
											width={bar - 2}
											height={Math.max(0, after - 1)}
										/>
									{/if}
									{#if wide && both.after.right < 1000 && both.before.right < 1000}
										<text x={middle - bar / 2 - 1} y={HEIGHT - before - 5} text-anchor="middle">
											{both.before.right}
										</text>
										<text
											class="strong"
											x={middle + bar / 2 + 1}
											y={HEIGHT - after - 5}
											text-anchor="middle"
										>
											{both.after.right}
										</text>
									{/if}
								{/if}
							</g>
							{#if hasDay(i)}
								<text
									class:strong={rowKey(fit) === chosen}
									x={newest && !wide ? middle + slot / 2 : middle}
									y={HEIGHT + 16}
									text-anchor={newest && !wide ? 'end' : 'middle'}
								>
									{formatDay(fit.at, now)}
								</text>
							{/if}
							{#if wide}
								<text x={middle} y={HEIGHT + 30} text-anchor="middle">
									{kind === 'few'
										? 'too few'
										: both === null
											? 'none'
											: `of ${formatCount(both.after.total)}`}
								</text>
							{/if}
						{/each}
					</g>
				</svg>
			</div>
		</div>
	</div>
{:else}
	<div class="list" data-slot="progress-fits">
		<!-- svelte-ignore a11y_no_noninteractive_element_interactions (the arrow keys move between its buttons) -->
		<div role="group" aria-label="Fits of {name}, newest first" onkeydown={move}>
			{#each rows as fit (rowKey(fit))}{@render choice(fit, 'row')}{/each}
		</div>
		{#if fits.length > rows.length}
			<p class="list__more">{fits.length - rows.length} more under Fits</p>
		{/if}
	</div>
{/if}

<style>
	.time {
		display: flex;
	}
	.axis {
		flex: none;
	}
	.time__plot {
		flex: 1;
		min-width: 0;
	}
	.time__plot[data-scrolls] {
		overflow-x: auto;
		overscroll-behavior-x: contain;
		scrollbar-width: thin;
		scrollbar-color: var(--border-strong) transparent;
	}
	.time__inner {
		position: relative;
	}
	.time__slots {
		position: absolute;
		inset: 0 auto 0 0;
		display: flex;
	}
	svg {
		position: relative;
		display: block;
		overflow: visible;
		pointer-events: none;
	}
	.choice {
		padding: 0;
		border: 0;
		background: transparent;
		color: var(--text-1);
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.choice--slot {
		flex: none;
		height: 100%;
	}
	.choice:hover,
	.choice[aria-pressed='true'] {
		background: var(--surface-2);
	}
	.choice:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
	.choice--row {
		display: grid;
		grid-template-columns: 120px 1fr;
		align-items: start;
		width: 100%;
		min-height: 26px;
		padding: var(--space-1) var(--space-2);
		font-size: var(--text-sm);
		font-variant-numeric: tabular-nums lining-nums;
	}
	.list__more {
		padding: var(--space-1) var(--space-2) 0;
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	text {
		fill: var(--text-3);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		font-variant-numeric: tabular-nums;
	}
	text.strong {
		fill: var(--text-1);
	}
	.grid {
		stroke: var(--border-subtle);
		shape-rendering: crispEdges;
	}
	.hatch,
	.before {
		fill: var(--border-strong);
	}
	.after {
		fill: var(--data-teal-fg);
	}
	.after--open {
		fill: var(--data-teal-bg);
		stroke: var(--data-teal-fg);
		stroke-width: 2;
	}
	.few,
	.none {
		stroke: var(--text-3);
	}
	.few {
		stroke-dasharray: 3 3;
	}
	.tip {
		display: flex;
		flex-direction: column;
		gap: 2px;
		color: var(--text-2);
		font-size: var(--text-xs);
		line-height: 17px;
	}
	.tip p {
		margin: 0;
	}
	.tip__when,
	.tip strong {
		color: var(--text-1);
		font-weight: var(--weight-medium);
	}
	.tip__share {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		font-variant-numeric: tabular-nums lining-nums;
	}
	.tip__key {
		flex: none;
		width: 10px;
		height: 10px;
		background: var(--border-strong);
	}
	.tip__key[data-bar='chosen'] {
		background: var(--data-teal-fg);
	}
	.tip__key[data-bar='not_chosen'] {
		border: 2px solid var(--data-teal-fg);
		background: var(--data-teal-bg);
	}
</style>
