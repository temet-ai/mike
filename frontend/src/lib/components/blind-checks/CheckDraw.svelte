<script lang="ts">
	import { SquareTerminal } from '@lucide/svelte';
	import type { BlindSession } from '$lib/api/blindChecks';
	import Part from '$lib/components/decisions/Part.svelte';
	import FilteredEmptyState from '$lib/components/shared/FilteredEmptyState.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import { Button } from '$lib/components/ui/button';
	import * as RadioGroup from '$lib/components/ui/radio-group';
	import { Select } from '$lib/components/ui/select';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { formatCount } from '$lib/decisions/format';
	import { QUESTION_OF } from '$lib/decisions/points';
	import { formatRelative } from '$lib/time';
	import type { CheckChoice } from './links';

	export interface PointChoice {
		point: string;
		label: string;
		answered: number;
	}

	/** The choice of a session and a point, and the button that draws a check of them. */
	interface Props {
		/** Null until they are read. */
		sessions: BlindSession[] | null;
		points: PointChoice[] | null;
		sessionsFailure?: string | null;
		pointsFailure?: string | null;
		/** The sessions are being read again. */
		looking?: boolean;
		session: string;
		point: string;
		/** A check is being drawn. */
		busy: boolean;
		/** How the last draw went, when it brought no check. */
		refusal: string | null;
		now?: number;
		onChoose: (choice: CheckChoice) => void;
		onDraw: () => void;
		onSessions: () => void;
		onPoints: () => void;
	}

	const {
		sessions,
		points,
		sessionsFailure = null,
		pointsFailure = null,
		looking = false,
		session,
		point,
		busy,
		refusal,
		now = Date.now(),
		onChoose,
		onDraw,
		onSessions,
		onPoints
	}: Props = $props();

	const options = $derived([
		{ value: '', label: 'Choose a point', disabled: true },
		...(points ?? []).map((one) => ({
			value: one.point,
			label: one.answered > 0 ? `${one.label}, ${formatCount(one.answered)} answered` : one.label
		}))
	]);
	const canDraw = $derived(session !== '' && point !== '' && !busy);
</script>

<Part title="Point">
	{#if pointsFailure !== null}
		<div class="failure failure--point">
			<LoadErrorBanner
				title="Could not load the points"
				detail={pointsFailure}
				onRetry={onPoints}
			/>
		</div>
	{/if}
	<div class="draws">
		<Select
			aria-label="Point"
			value={point}
			{options}
			disabled={points === null || pointsFailure !== null}
			onchange={(event) => onChoose({ session, point: event.currentTarget.value })}
		/>
		<p class="asks">{QUESTION_OF[point] ?? ''}</p>
		<Button disabled={!canDraw} aria-busy={busy} onclick={onDraw}>
			<!-- Both words hold the width, so the button stays as it is while it works. -->
			<span class="draw">
				<span data-hidden={busy ? '' : undefined} aria-hidden={busy}>Draw a check</span>
				<span data-hidden={busy ? undefined : ''} aria-hidden={!busy}>Drawing</span>
			</span>
		</Button>
	</div>
	<div class="refusal" role="alert">
		{#if refusal !== null}<p>{refusal}</p>{/if}
	</div>
</Part>
<div class="choose">
	<Part
		title="Session"
		help="Sessions you type in yourself, latest prompt first. The reply counts only in the one you choose."
		flush
	>
		{#if sessionsFailure !== null}
			<div class="failure">
				<LoadErrorBanner
					title="Could not load the sessions"
					detail={sessionsFailure}
					onRetry={onSessions}
				/>
			</div>
		{:else if sessions === null}
			<p class="sr-only" role="status">Loading sessions</p>
			<div class="waiting">
				{#each { length: 5 }, i (i)}
					<Skeleton style="width: {i % 2 === 0 ? 46 : 34}%" />
				{/each}
			</div>
		{:else if sessions.length === 0}
			<FilteredEmptyState
				icon={SquareTerminal}
				filtered={false}
				emptyText="No session can take a check now"
				emptySubtext="Start a Claude Code session, type a first message in it, then look again."
				filteredText=""
			/>
			<div class="again">
				<Button variant="outline" disabled={looking} onclick={onSessions}>Look again</Button>
			</div>
		{:else}
			<RadioGroup.Root
				class="sessions"
				name="blind-check-session"
				aria-label="Session"
				value={session}
				onValueChange={(value) => onChoose({ session: value, point })}
			>
				{#each sessions as one (one.id)}
					<RadioGroup.Item value={one.id}>
						{#snippet label()}
							<span class="session">
								<span class="session__name">{one.name}</span>
								<span class="session__more">{one.project ?? ''}</span>
								<span class="session__more">
									{formatRelative(one.last_prompt_at, now)}
								</span>
							</span>
						{/snippet}
					</RadioGroup.Item>
				{/each}
			</RadioGroup.Root>
		{/if}
	</Part>
</div>

<style>
	.failure {
		padding: 0 var(--space-4) var(--space-4);
	}
	.failure--point {
		padding-inline: 0;
	}
	.waiting {
		display: flex;
		flex-direction: column;
		gap: var(--space-5);
		padding: var(--space-2) var(--space-4) var(--space-4);
	}
	.again {
		display: flex;
		justify-content: center;
		padding-bottom: var(--space-6);
	}
	.choose {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	:global(.sessions) {
		margin-bottom: var(--space-2);
	}
	/* The marker stands under the heading. */
	:global(.sessions .rgi__row.rgi__row) {
		padding-inline: var(--space-4);
	}
	:global(.sessions .rgi__title > .session) {
		flex: 1 1 100%;
	}
	.session {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 150px 122px;
		gap: 0;
		align-items: baseline;
	}
	/* As wide as the last columns of the open checks, so that the two lists line up. */
	.session__name {
		padding-right: var(--space-4);
		overflow-wrap: anywhere;
	}
	.session__more {
		color: var(--text-3);
		font-size: var(--text-xs);
		overflow-wrap: anywhere;
	}
	.draws {
		display: grid;
		grid-template-columns: 340px minmax(0, 1fr) auto;
		gap: var(--space-4);
		align-items: center;
	}
	.asks {
		color: var(--text-1);
		font-size: var(--text-sm);
		line-height: 18px;
		text-wrap: pretty;
	}
	.draw {
		display: inline-grid;
	}
	.draw > span {
		grid-area: 1 / 1;
	}
	.draw > [data-hidden] {
		visibility: hidden;
	}
	/* Two lines are kept, so that a refusal moves no session. */
	.refusal {
		min-height: 36px;
		margin-block: var(--space-2) calc(-1 * var(--space-2));
		color: var(--status-danger-fg);
		font-size: var(--text-sm);
		line-height: 18px;
		overflow-wrap: anywhere;
	}
</style>
