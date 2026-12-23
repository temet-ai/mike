<!--
@component
What sessions found they had left out when they were held before they stopped: the last seven days
as one figure ("27 of 39 checks"), the same two numbers for every week as bars with the numbers
written under them, and the finds, newest first. In a bar the outline is every check of that week
and the filled part the checks that found something, all weeks on one scale. Until the answer is
there the frame holds its place; no checks yet shows one line saying so; a failed load shows the
load error with a retry.
-->
<script lang="ts">
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import { Button } from '$lib/components/ui/button';
	import type { FinishChecksResponse } from '$lib/api/improvement';
	import PartPlaceholder from './PartPlaceholder.svelte';
	import CaseRow from './CaseRow.svelte';
	import { weekStartDay } from './repeatedAsks';

	interface Props {
		checks: FinishChecksResponse | null;
		loading?: boolean;
		error: string | null;
		onRetry: () => void;
		onShowOlder: () => Promise<void>;
	}

	const { checks, loading = false, error, onRetry, onShowOlder }: Props = $props();

	let loadingOlder = $state(false);
	let olderError = $state<string | null>(null);

	const weeks = $derived(checks?.weeks ?? []);
	const latest = $derived(weeks.at(-1));
	const tallest = $derived(Math.max(1, ...weeks.map((week) => week.checks)));

	function share(count: number, of: number): string {
		return `${(count / of) * 100}%`;
	}

	async function showOlder(): Promise<void> {
		loadingOlder = true;
		olderError = null;
		try {
			await onShowOlder();
		} catch (e) {
			olderError = e instanceof Error ? e.message : String(e);
		} finally {
			loadingOlder = false;
		}
	}
</script>

{#if error}
	<LoadErrorBanner title="Could not load what sessions had left out." detail={error} {onRetry} />
{:else if loading}
	<div class="lo-panel edge mech-group">
		<div class="band-body pt-3">
			<PartPlaceholder label="Loading what sessions had left out…" />
		</div>
	</div>
{:else if !checks || checks.checks === 0}
	<p class="lo-empty">
		No session was checked before it stopped in the last {weeks.length || 12} weeks.
	</p>
{:else}
	<div class="lo">
		<div class="lo-panel edge mech-group" data-slot="left-out">
			<div class="lo-top">
				<p class="lo-figure" data-testid="left-out-figure">
					<span class="lo-big">{latest?.finds ?? 0} of {latest?.checks ?? 0} checks</span>
					<span class="lo-cap">found something in the last 7 days</span>
				</p>
				<ol class="lo-weeks" aria-label="Checks that found something, by week">
					{#each weeks as week (week.week_start)}
						<li class="lo-week" data-testid="left-out-week">
							<span class="lo-bar-box" aria-hidden="true">
								{#if week.checks > 0}
									<span class="lo-bar" style:height={share(week.checks, tallest)}>
										<span class="lo-bar-finds" style:height={share(week.finds, week.checks)}></span>
									</span>
								{:else}
									<span class="lo-bar-none"></span>
								{/if}
							</span>
							{#if week.checks > 0}
								<span class="lo-num">{week.finds}</span>
								<span class="lo-of">of {week.checks}</span>
							{:else}
								<span class="lo-num lo-num--none">
									<span aria-hidden="true">—</span><span class="sr-only">no checks</span>
								</span>
							{/if}
							<span class="lo-day">{weekStartDay(week.week_start)}</span>
						</li>
					{/each}
				</ol>
			</div>
			<p class="lo-legend">
				Each bar is a week, dated by its first day. The outline is every check, the filled part the
				checks that found something.
			</p>
			{#each checks.found as find (find.turn_id)}
				<CaseRow of={{ ...find, kind: 'find', said: find.missing, answer: null }} />
			{/each}
		</div>
		{#if checks.found.length === 0}
			<p class="lo-empty">Every check in these weeks found that nothing was missing.</p>
		{:else}
			<div class="lo-more">
				<span class="lo-shown">{checks.found.length} of {checks.finds} shown, newest first</span>
				{#if checks.next_before !== null}
					<Button
						variant="outline"
						size="sm"
						disabled={loadingOlder}
						aria-busy={loadingOlder}
						onclick={showOlder}
					>
						Show older
					</Button>
				{/if}
				{#if olderError}
					<span class="lo-error" role="alert">Could not load older ones: {olderError}</span>
				{/if}
			</div>
		{/if}
	</div>
{/if}

<style>
	.lo-empty {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.lo {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
	}
	.lo-panel {
		--edge: var(--edge-sm);
		min-width: 0;
	}
	.lo-top {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-4) var(--space-6);
		padding: var(--space-4);
	}
	.lo-figure {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		margin: 0;
	}
	.lo-big {
		color: var(--text-1);
		font: var(--weight-display) var(--text-xl) / var(--leading-tight) var(--font-display);
		font-variant-numeric: tabular-nums;
	}
	.lo-cap {
		font-size: var(--text-xs);
		color: var(--text-3);
	}
	.lo-weeks {
		display: flex;
		gap: var(--space-2);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.lo-week {
		display: grid;
		grid-template-rows: auto auto 1lh 1lh;
		justify-items: center;
		inline-size: 2.75rem;
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		font-variant-numeric: tabular-nums;
	}
	.lo-bar-box {
		display: flex;
		align-items: flex-end;
		justify-content: center;
		block-size: 4rem;
		inline-size: 1.25rem;
	}
	.lo-bar {
		display: flex;
		align-items: flex-end;
		box-sizing: border-box;
		inline-size: 100%;
		min-block-size: 3px;
		border: var(--hairline) solid var(--data-teal-border);
	}
	.lo-bar-finds {
		inline-size: 100%;
		background: var(--data-teal-fg);
	}
	.lo-bar-none {
		inline-size: 100%;
		block-size: var(--hairline);
		background: var(--border-subtle);
	}
	.lo-num {
		margin-top: var(--space-1);
		color: var(--text-1);
	}
	.lo-num--none {
		color: var(--text-3);
	}
	.lo-day {
		grid-row: 4;
	}
	.lo-of,
	.lo-day,
	.lo-legend {
		color: var(--text-3);
	}
	.lo-legend {
		margin: 0;
		padding: var(--space-2) var(--space-4);
		font-size: var(--text-xs);
	}
	.lo-more {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
		min-block-size: 1.75rem;
	}
	.lo-shown {
		font-size: var(--text-xs);
		color: var(--text-3);
	}
	.lo-error {
		font-size: var(--text-sm);
		color: var(--status-danger-fg);
	}
</style>
