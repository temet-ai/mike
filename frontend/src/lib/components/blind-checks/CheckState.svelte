<script lang="ts" module>
	import { CircleCheck, CircleOff, CircleX, Keyboard, Undo2 } from '@lucide/svelte';
	import type { StatusMarkTone } from '$lib/components/ui/status-mark';

	const LOOK = {
		waiting: { icon: Keyboard, tone: 'quiet' },
		stored: { icon: CircleCheck, tone: 'success' },
		unknown: { icon: CircleX, tone: 'danger' },
		taken_back: { icon: Undo2, tone: 'strong' },
		closed: { icon: CircleOff, tone: 'quiet' }
	} as const satisfies Record<string, { icon: typeof Keyboard; tone: StatusMarkTone }>;
</script>

<script lang="ts">
	import { TriangleAlert, Unplug } from '@lucide/svelte';
	import type { ResolvedPathname } from '$app/types';
	import { NO_ANSWER, type BlindState } from '$lib/api/blindChecks';
	import { Button } from '$lib/components/ui/button';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import { formatInstant, formatMoment } from '$lib/decisions/format';
	import type { LoadFailure } from '$lib/decisions/loaded.svelte';
	import { isOpen, stateLines, stateTitle } from './words';

	/** Where a check stands, and what can be done next. */
	interface Props {
		/** Null until it was read once. */
		state: BlindState | null;
		closesAt: string | null;
		/** Why the state cannot be read now. */
		failure: LoadFailure | null;
		/** The decision with mike's answer, once the reply is stored. */
		decisionHref: ResolvedPathname | null;
		anotherHref: ResolvedPathname;
	}

	const { state, closesAt, failure, decisionHref, anotherHref }: Props = $props();

	const view = $derived.by(() => {
		if (failure !== null) {
			const silent = failure.status === NO_ANSWER || failure.status === null;
			return {
				icon: silent ? Unplug : TriangleAlert,
				tone: 'danger' as StatusMarkTone,
				label: silent ? 'mike does not answer' : 'Cannot read the state',
				lines: [silent ? 'The page asks again every 5 seconds.' : failure.message],
				at: null
			};
		}
		if (state === null) return null;
		const title = stateTitle(state);
		return {
			...LOOK[state.state],
			label:
				state.state === 'stored' && state.answer !== null ? `${title}: ${state.answer}` : title,
			lines: stateLines(state, formatMoment(closesAt)),
			at: 'at' in state ? state.at : null
		};
	});
	const over = $derived(failure === null && !isOpen(state));
</script>

<div class="state" role="status" aria-live="polite" data-slot="check-state">
	{#if view === null}
		<span class="sr-only">Loading the state</span>
		<Skeleton style="width: 46%" />
		<Skeleton style="width: 80%; margin-top: var(--space-3)" />
	{:else}
		<div class="state__head">
			<StatusMark icon={view.icon} tone={view.tone} label={view.label} size={13} />
			{#if view.at !== null}
				<span class="state__at">
					Sent <time datetime={view.at}>{formatInstant(view.at)}</time>
				</span>
			{/if}
		</div>
		{#each view.lines as line (line)}<p>{line}</p>{/each}
		{#if over}
			<div class="state__next">
				{#if decisionHref !== null}
					<Button size="sm" href={decisionHref}>Open decision</Button>
				{/if}
				<Button variant="outline" size="sm" href={anotherHref}>Draw another</Button>
			</div>
		{/if}
	{/if}
</div>

<style>
	/* Room for three lines and the buttons, so that no state is taller than another. */
	.state {
		box-sizing: border-box;
		min-height: 152px;
		padding: var(--space-4);
		color: var(--text-2);
		font-size: var(--text-sm);
		line-height: 1.5;
		overflow-wrap: anywhere;
	}
	.state__head {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 0 var(--space-4);
		margin-bottom: var(--space-1);
	}
	.state__head > :global([data-slot='status-mark']) {
		font-size: var(--text-md);
		line-height: 20px;
	}
	.state__at {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.state > p {
		margin: 0;
		text-wrap: pretty;
	}
	.state__next {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
</style>
