<script lang="ts">
	import { formatClockAbsolute, formatClockLabel } from '$lib/time';
	import type { FleetSeatWait } from './types';

	interface Props {
		waits: FleetSeatWait[];
		now: number;
	}

	const { waits, now }: Props = $props();

	const ANSWERS = { holds: 'yes', not_yet: 'not yet', unsure: 'unsure' };
	const ENDS = {
		armed: '',
		fired: 'condition met',
		missed: 'deadline passed',
		failed: 'could not wake the seat',
		cancelled: 'cancelled'
	};
</script>

{#snippet clock(iso: string)}
	<time datetime={iso} title={formatClockAbsolute(iso)}>{formatClockLabel(iso, now)}</time>
{/snippet}

<ul class="sw" data-slot="seat-waits">
	{#each waits as wait (wait.condition)}
		<li class="sw-wait" data-state={wait.state}>
			<p class="sw-for">
				{wait.waits_for}
			</p>
			<dl class="sw-facts">
				{#if wait.kind === 'time'}
					<dt>at</dt>
					<dd>{@render clock(wait.not_before)}</dd>
				{/if}
				{#if wait.state !== 'armed'}
					<dt>ended</dt>
					<dd>{ENDS[wait.state]}</dd>
				{:else if wait.deadline}
					<dt>deadline</dt>
					<dd>{@render clock(wait.deadline)}</dd>
				{:else if wait.kind !== 'time'}
					<dt>deadline</dt>
					<dd>none</dd>
				{/if}
				{#if wait.last_verdict}
					<dt>last answer</dt>
					<dd>
						{ANSWERS[wait.last_verdict.answer]}, {@render clock(wait.last_verdict.at)}
						<span class="sw-reason">{wait.last_verdict.reason}</span>
					</dd>
				{/if}
			</dl>
		</li>
	{/each}
</ul>

<style>
	.sw {
		display: flex;
		flex-direction: column;
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.sw-wait {
		padding: var(--space-2) 0;
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.sw-wait:first-child {
		border-top: 0;
		padding-top: 0;
	}
	.sw-wait:last-child {
		padding-bottom: 0;
	}
	.sw-for {
		margin: 0 0 var(--space-1);
		font-size: 13.5px;
		line-height: 1.45;
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
	.sw-facts {
		display: grid;
		grid-template-columns: 11ch minmax(0, 1fr);
		gap: 2px var(--space-2);
		margin: 0;
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		font-variant-numeric: tabular-nums;
	}
	.sw-facts dt {
		color: var(--text-3);
	}
	.sw-facts dd {
		margin: 0;
		color: var(--text-1);
	}
	.sw-reason {
		display: block;
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
</style>
