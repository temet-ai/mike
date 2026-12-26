<script lang="ts">
	import type { ResolvedPathname } from '$app/types';
	import type { PointSummary } from '$lib/api/decisions';
	import { DataTableCell, DataTableRow } from '$lib/components/ui/data-table';
	import { formatCount, formatDay, formatMs, NO_VALUE } from '$lib/decisions/format';
	import { marksOf } from '$lib/decisions/list';
	import { formatRelative } from '$lib/time';
	import ProvenCell from './ProvenCell.svelte';
	import StateGlyph from './StateGlyph.svelte';

	interface Props {
		point: PointSummary;
		href: ResolvedPathname;
		/** The model that stands above the table. A row names its own only when it differs. */
		usual?: string | null;
		now?: number;
	}

	const { point, href, usual = null, now = Date.now() }: Props = $props();

	// Any field may be missing from an older mike, so each is read on its own.
	const volume = $derived(point.volume);
	const time = $derived(point.time);
	const effects = $derived(point.effects);
	const partial = $derived(point.labels?.partial);
	const marks = $derived(marksOf(point, usual));
	const idle = $derived(volume?.asked === 0);
	const skipped = $derived((volume?.bypassed ?? []).reduce((sum, by) => sum + by.count, 0));

	const askedUnder = $derived.by(() => {
		const lines: string[] = [];
		if (typeof volume?.eligible === 'number') lines.push(`of ${formatCount(volume.eligible)}`);
		if (skipped > 0) lines.push(`${formatCount(skipped)} skipped`);
		if (volume?.by_rule) lines.push(`${formatCount(volume.by_rule)} by rule`);
		if (volume?.by_fit) lines.push(`${formatCount(volume.by_fit)} by a learned model`);
		if (idle && point.last_asked_at) lines.push(`last ${formatDay(point.last_asked_at, now)}`);
		if (idle && point.last_asked_at === null && !volume?.by_rule && !volume?.by_fit)
			lines.push('never asked');
		return lines;
	});
	const answeredUnder = $derived(
		(
			[
				[volume?.refused, 'not sent'],
				[volume?.timeouts, 'timed out'],
				[volume?.errors, 'failed']
			] as const
		).flatMap(([count, words]) => (count ? [`${formatCount(count)} ${words}`] : []))
	);
	const reviewers = $derived(
		(
			[
				['Claude', point.labels?.claude],
				['Jev', point.labels?.jev]
			] as const
		).flatMap(([name, share]) =>
			share && share.total > 0
				? [`${name} ${formatCount(share.right)} of ${formatCount(share.total)}`]
				: []
		)
	);

	const unsent = (value: unknown) => value === undefined;
</script>

{#snippet none()}<span class="sr-only">none</span>{/snippet}
{#snippet count(value: number | undefined)}
	{value === undefined ? NO_VALUE : formatCount(value)}
{/snippet}

<tbody
	class="point"
	data-point={point.point}
	data-inactive={point.state === 'inactive' ? '' : undefined}
>
	<DataTableRow>
		<DataTableCell>
			<div class="point__name">
				<span class="point__glyph"><StateGlyph state={point.state} /></span>
				<div>
					<a class="point__link" {href}>{point.label ?? point.point}</a>
					{#if marks.length > 0}<span class="point__marks">{marks.join(', ')}</span>{/if}
					<p class="point__why">{point.why ?? NO_VALUE}</p>
				</div>
			</div>
		</DataTableCell>
		<DataTableCell align="end">
			<div class="num" data-quiet={idle ? '' : undefined}>{@render count(volume?.asked)}</div>
			{#each askedUnder as line (line)}<div class="under">{line}</div>{/each}
		</DataTableCell>
		<DataTableCell align="end">
			{#if idle}
				{@render none()}
			{:else}
				<div class="num">{@render count(volume?.answered)}</div>
				{#each answeredUnder as line (line)}<div class="under">{line}</div>{/each}
			{/if}
		</DataTableCell>
		<DataTableCell align="end">
			{#if idle}
				{@render none()}
			{:else}
				<div class="num">{@render count(volume?.applied)}</div>
				{#if point.last_applied_at}
					<div class="under">{formatRelative(point.last_applied_at, now)}</div>
				{/if}
			{/if}
		</DataTableCell>
		<DataTableCell align="end">
			{#if unsent(time)}
				<div class="num">{NO_VALUE}</div>
			{:else if idle || time.p50_ms === null}
				{@render none()}
			{:else}
				<div class="num">{formatMs(time.p50_ms)}</div>
				{#if typeof time.p95_ms === 'number'}
					<div class="under">95% {formatCount(Math.round(time.p95_ms))}</div>
				{/if}
				{#if typeof time.end_to_end_p50_ms === 'number'}
					<div class="under">in all {formatCount(Math.round(time.end_to_end_p50_ms))}</div>
				{/if}
			{/if}
		</DataTableCell>
		<DataTableCell align="end" class="point__proven">
			<ProvenCell share={point.labels?.independent} />
		</DataTableCell>
		<DataTableCell align="end">
			{#if partial === undefined}
				<div class="clue">{NO_VALUE}</div>
			{:else if partial.total > 0}
				<div class="clue">{formatCount(partial.right)} for</div>
				<div class="under">{formatCount(partial.total - partial.right)} against</div>
			{:else}
				{@render none()}
			{/if}
		</DataTableCell>
		<DataTableCell>
			{#if point.labels?.claude === undefined && point.labels?.jev === undefined}
				<div class="under under--first">{NO_VALUE}</div>
			{:else}
				{#each reviewers as line (line)}
					<div class="under under--first">{line}</div>
				{:else}
					{@render none()}
				{/each}
			{/if}
		</DataTableCell>
		<DataTableCell align="end">
			{#if effects === undefined}
				<div class="num">{NO_VALUE}</div>
			{:else if effects.recorded === 0}
				{@render none()}
			{:else}
				<div class="num">{@render count(effects.delivered)}</div>
				{#if effects.failed > 0}<div class="under">{formatCount(effects.failed)} did not</div>{/if}
			{/if}
		</DataTableCell>
	</DataTableRow>
</tbody>

<style>
	.point {
		position: relative;
		--name: var(--text-strong);
		--figure: var(--point-figure, var(--text-1));
	}
	.point[data-inactive] {
		--name: var(--text-3);
		--figure: var(--text-3);
		--why: var(--text-3);
		--rate-cell-text: var(--text-3);
		--rate-cell-fill: var(--border-strong);
	}
	.point__name {
		display: flex;
		gap: var(--space-2);
	}
	.point__glyph {
		display: inline-flex;
		padding-top: 3px;
	}
	.point__link {
		color: var(--name);
		font-size: var(--text-md);
		line-height: 20px;
		text-decoration: none;
		overflow-wrap: anywhere;
	}
	/* The link covers its row, so a click anywhere, a middle click and "copy link" all reach it. */
	.point__link::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.point__link:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.point__link:focus-visible {
		outline: none;
	}
	.point__link:focus-visible::after {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
	.point__marks {
		margin-left: var(--space-1);
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.point__why {
		margin: 2px 0 0;
		color: var(--why, var(--text-2));
		font-size: var(--text-xs);
		line-height: 1.45;
		text-wrap: pretty;
	}
	.num {
		color: var(--figure);
		font-size: var(--text-md);
		line-height: 20px;
		font-variant-numeric: tabular-nums lining-nums;
	}
	.num[data-quiet] {
		color: var(--text-3);
	}
	.clue {
		color: var(--text-3);
		font-size: var(--text-sm);
		line-height: 20px;
		font-variant-numeric: tabular-nums lining-nums;
	}
	.under {
		color: var(--text-3);
		font-size: var(--text-xs);
		line-height: 16px;
		font-variant-numeric: tabular-nums lining-nums;
	}
	.under--first {
		line-height: 20px;
	}
	.clue,
	.clue + .under {
		white-space: nowrap;
	}
	/* The percentage stands on the line of the other figures. */
	.point :global(.point__proven) {
		padding: 3px 0 0;
	}
</style>
