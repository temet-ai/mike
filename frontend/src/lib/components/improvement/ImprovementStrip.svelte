<!--
@component
The summary strip under the "What the judge did" header: what is waiting on you (each count
selects its tab below), what changed in the last 7 days, and the corrected share last week. A number
that is still loading is a bar of its size and one that could not be loaded a dash, so the strip has
one height throughout; a failed summary says so beside the numbers.
Full bleed across the page's scroll container (`100cqi`, past the page's 1600px cap), hairline top
and bottom, cyan-dim wash, as the Sessions orientation strip.
-->
<script lang="ts">
	import type { ImprovementSummary, TrendPoint } from '$lib/api/improvement';
	import { sharePct } from './correctionTrend';
	import { RefreshCw } from '@lucide/svelte';
	import { Button } from '$lib/components/ui/button';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import type { WaitingCount, WaitingCounts, WaitingTab } from './WaitingForYou.svelte';

	interface Props {
		counts: WaitingCounts;
		/** `null` when it could not be loaded. */
		week: ImprovementSummary['week'] | 'loading' | null;
		error: string | null;
		/** `null` when it could not be loaded. */
		latest: TrendPoint | 'loading' | null;
		onPick: (tab: WaitingTab) => void;
		onRetry: () => void;
	}

	const { counts, week, error, latest, onPick, onRetry }: Props = $props();

	const waiting = $derived<{ tab: WaitingTab; label: string; count: WaitingCount }[]>([
		{ tab: 'lessons', label: 'Lessons', count: counts.lessons },
		{ tab: 'directives', label: 'Directives', count: counts.directives }
	]);

	function countWords(count: WaitingCount): string {
		if (count === 'loading') return 'still loading';
		return count === null ? 'not loaded' : String(count);
	}
</script>

{#snippet number(value: string | number | 'loading' | null)}
	{#if value === 'loading'}
		<span class="ims-wait"><Skeleton class="h-[0.7lh]" /></span>
	{:else}
		{value ?? '—'}
	{/if}
{/snippet}

<div class="ims" data-slot="improvement-strip">
	<div class="ims-group">
		<p class="machine ims-cap" id="ims-waiting-cap">Waiting on you</p>
		<dl class="ims-facts" aria-labelledby="ims-waiting-cap">
			{#each waiting as item (item.tab)}
				<div class="ims-fact ims-fact--pick">
					<dt>{item.label}</dt>
					<dd class="ims-num">
						<button
							type="button"
							class="ims-pick"
							class:ims-pick--live={typeof item.count === 'number' && item.count > 0}
							aria-label={`${item.label}: ${countWords(item.count)}. Show them`}
							onclick={() => onPick(item.tab)}
						>
							{@render number(item.count)}
						</button>
					</dd>
				</div>
			{/each}
		</dl>
	</div>
	<div class="ims-group ims-group--week">
		<p class="machine ims-cap" id="ims-week-cap">Last 7 days</p>
		<dl class="ims-facts" aria-labelledby="ims-week-cap">
			<div class="ims-fact">
				<dt>Lessons approved</dt>
				<dd class="ims-num">
					{@render number(week === 'loading' ? week : (week?.lessonsApproved ?? null))}
				</dd>
				<dd class="ims-sub">
					{#if week === 'loading'}
						<Skeleton class="inline-block h-[0.7lh] align-middle w-[11ch]" />
					{:else if week === null}
						Not loaded
					{:else}
						{week.lessonsRejected} rejected
					{/if}
				</dd>
			</div>
			<div class="ims-fact">
				<dt>Corrected turns, last week</dt>
				<dd class="ims-num">
					{@render number(latest === null || latest === 'loading' ? latest : sharePct(latest))}
				</dd>
				<dd class="ims-sub">
					<span class="ims-of">
						{#if latest === 'loading'}
							<Skeleton class="inline-block h-[0.7lh] w-[19ch] align-middle" />
						{:else}
							{latest === null ? 'Not loaded' : `of ${latest.n} judged turns`}
						{/if}
					</span>
					· <a class="ims-link" href="#imp-better">See the trend</a>
				</dd>
			</div>
		</dl>
	</div>
	{#if error}
		<div class="ims-error" role="alert">
			<p>Could not load the lessons approved and rejected: {error}</p>
			<Button variant="outline" size="sm" onclick={onRetry}>
				<RefreshCw class="size-3" aria-hidden="true" />
				<span>Retry</span>
			</Button>
		</div>
	{/if}
</div>

<style>
	.ims {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-4) var(--space-7);
		box-sizing: border-box;
		width: 100cqi;
		max-width: none;
		margin-inline: calc(-1 * var(--space-6)) 0;
		padding: var(--space-4) var(--space-6);
		border-block: var(--hairline) solid var(--border-subtle);
		background: linear-gradient(100deg, var(--funk-cyan-dim), transparent 65%);
	}
	.ims-group {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
	}
	.ims-group--week {
		padding-left: var(--space-7);
		border-left: var(--hairline) solid var(--border-subtle);
	}
	.ims-cap {
		margin: 0;
		font-size: var(--text-caption);
		color: var(--text-3);
	}
	.ims-facts {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-6);
		margin: 0;
	}
	.ims-fact {
		position: relative;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.ims-fact dt {
		order: 2;
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.ims-num {
		order: 1;
		margin: 0;
		color: var(--text-1);
		font: var(--weight-display) var(--text-xl) / var(--leading-tight) var(--font-display);
		font-variant-numeric: tabular-nums;
	}
	.ims-sub {
		order: 3;
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	/* As wide as a week of a thousand turns, so the link after it stays where it is. */
	.ims-of {
		display: inline-block;
		min-width: 20ch;
	}
	.ims-pick {
		padding: 0;
		vertical-align: top;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		cursor: pointer;
	}
	.ims-pick::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	.ims-pick--live {
		color: var(--signal-active);
	}
	.ims-fact--pick:hover .ims-pick {
		color: var(--text-strong);
	}
	.ims-pick:focus-visible {
		outline: none;
	}
	.ims-pick:focus-visible::after {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.ims-link {
		color: var(--interactive-active-fg);
		text-underline-offset: var(--space-1);
	}
	.ims-link:hover {
		text-decoration: underline;
	}
	.ims-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.ims-wait {
		display: flex;
		align-items: center;
		width: 2ch;
		height: 1lh;
	}
	.ims-error {
		display: flex;
		flex: 1 1 16rem;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-3);
		font-size: var(--text-sm);
		color: var(--status-danger-fg);
	}
	.ims-error p {
		margin: 0;
	}
	@container (max-width: 719.98px) {
		.ims {
			flex-direction: column;
			margin-inline: calc(-1 * var(--space-3)) 0;
			padding-inline: var(--space-3);
		}
		.ims-group--week {
			padding-left: 0;
			padding-top: var(--space-3);
			border-left: 0;
			border-top: var(--hairline) solid var(--border-subtle);
		}
	}
</style>
