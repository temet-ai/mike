<script lang="ts">
	import { Info, Play } from '@lucide/svelte';
	import { resolve } from '$app/paths';
	import type { ScheduledJob } from '$lib/api/scheduledJobs';
	import { machineLabel } from '$lib/format';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import { formatSastStamp } from '$lib/time';
	import { Button } from '$lib/components/ui/button';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import { Switch } from '$lib/components/ui/switch';
	import { fixSegments } from './fixLinks';
	import { sastText, windowRange, type Segment } from './jobClock';
	import ScheduledJobLane from './ScheduledJobLane.svelte';
	import { fixText, namedCauseFix, rowView, runsOnAnotherMachine } from './scheduledJobs';
	import { lastRunFailed, textReportsAlarm } from '$lib/scheduledJobStatus';

	interface Props {
		job: ScheduledJob;
		machineUuid: string | null;
		now: number;
		timeZone: string;
		open: boolean;
		onToggle: () => void;
		/** A "Run now" press was accepted and the row has not reported the run yet. */
		queued?: boolean;
		/** Why the last press was refused; replaces the next-run line. */
		runError?: string | null;
		onRun?: () => void;
		/** The position the switch was just set to, while the change is being saved. */
		switchPending?: boolean | null;
		/** Why the last switch change was refused; replaces the next-run line. */
		switchError?: string | null;
		onSetEnabled?: (on: boolean) => void;
		/** What runs with the hovered job; lit in every lane. */
		highlight?: Segment[];
		onLaneHover?: (segments: Segment[]) => void;
	}

	const {
		job,
		machineUuid,
		now,
		timeZone,
		open,
		onToggle,
		queued = false,
		runError = null,
		onRun,
		switchPending = null,
		switchError = null,
		onSetEnabled,
		highlight = [],
		onLaneHover
	}: Props = $props();

	const view = $derived(rowView(job, { queued, machineUuid, now, timeZone }));
	const detailId = $derived(`sj-more-${job.id}`);
	const shownOn = $derived(switchPending ?? job.enabled);
	const switchLocked = $derived(job.enabled_key === null || switchPending !== null);
	const switchTip = $derived(
		job.enabled_key === null
			? 'This mike does not say which setting turns the job on.'
			: shownOn
				? 'Runs on its schedule. Turn off to stop scheduled runs.'
				: 'Turn on to run on its schedule again.'
	);
	const windowText = $derived(
		job.window && job.window.hours_utc.length > 0 ? windowRange(job.window, now, timeZone) : '—'
	);
	const stamp = (iso: string | null): string => (iso ? formatSastStamp(iso) : '—');
	/** The in-app pages a fix names; its text shows through the markdown renderer. */
	const cause = $derived(namedCauseFix(job));
	const alarmed = $derived(textReportsAlarm(job.detail));
	/** What a closed row's first alarm is about; a worker that needs a look takes the line instead. */
	const about = $derived(
		view.status === 'alarm' && !view.worker && !open
			? (view.alarms.find((alarm) => alarm.about !== null)?.about ?? null)
			: null
	);
	/** The cause the server names is the fix; the job's generic how-to moves behind a hint on Output. */
	const fixLine = $derived(cause ?? (!alarmed && job.fix ? fixText(job.fix) : null));
	const howTo = $derived((cause !== null || alarmed) && job.fix ? fixText(job.fix) : null);
	/** The row's own line already says how often in a row it failed the same way. */
	const showFailures = $derived(
		view.streak === null && !(job.consecutive_failures === 0 && lastRunFailed(job))
	);
	const fixLinks = $derived(
		fixSegments(fixLine ?? '').filter((segment) => segment.kind === 'link' && !segment.external)
	);
	const remote = $derived(runsOnAnotherMachine(job, machineUuid));
	const startedBy = $derived(
		job.last_trigger === 'schedule' ? 'schedule' : job.last_trigger === 'manual' ? 'hand' : '—'
	);
	const alert = $derived(
		switchError ? `Not changed. ${switchError}` : runError ? `Not started. ${runError}` : null
	);
</script>

<li
	class="sj-row"
	data-slot="scheduled-job"
	data-job-id={job.id}
	data-state={job.state}
	data-status={view.status}
	data-open={open ? '' : undefined}
	data-attention={view.attention ? '' : undefined}
>
	<div class="sj-name-cell">
		<button
			type="button"
			class="sj-name"
			data-slot="scheduled-job-name"
			data-motion="hover press"
			aria-expanded={open}
			aria-controls={detailId}
			onclick={onToggle}
		>
			{job.label}
		</button>
		{#if job.group === 'learning_and_memory'}
			<a class="sj-loop-link" data-slot="scheduled-job-loop-link" href={resolve('/memory')}>
				See it in the loop
			</a>
		{/if}
	</div>
	<span class="sj-status">
		<Tooltip text={view.statusTip}>
			{#snippet child({ props })}
				<span {...props} class="sj-status-tip">
					<StatusMark
						icon={view.icon}
						label={view.word}
						tone={view.tone}
						spin={view.spin}
						data-slot="scheduled-job-state"
						data-status={view.status}
					/>
				</span>
			{/snippet}
		</Tooltip>
		{#if view.worker}
			{@const worker = view.worker}
			<Tooltip text={worker.tip}>
				{#snippet child({ props })}
					<span {...props} class="sj-status-tip">
						<StatusMark
							icon={worker.icon}
							label={worker.word}
							tone={worker.tone}
							data-slot="scheduled-job-worker"
							data-status={worker.status}
						/>
					</span>
				{/snippet}
			</Tooltip>
		{:else if about}
			<span class="sj-about">
				<a class="sj-link sj-about-link" data-slot="scheduled-job-about" href={about.href}>
					{about.label}
				</a>
				{#if view.alarms.length > 1}+{view.alarms.length - 1}{/if}
			</span>
		{/if}
	</span>
	<div class="sj-lane-cell">
		<ScheduledJobLane
			{job}
			tone={view.laneTone}
			{now}
			{timeZone}
			{highlight}
			onHover={onLaneHover}
		/>
	</div>
	<div class="sj-when" data-slot="scheduled-job-when">
		{#if view.streak}
			<span class="sj-when-streak" data-slot="scheduled-job-streak">{view.streak}</span>
		{:else}
			<span class="sj-when-last" data-slot="scheduled-job-last">{view.lastRan}</span>
		{/if}
		{#if alert}
			<span class="sj-when-next sj-error" role="alert" data-slot="scheduled-job-error">
				{alert}
			</span>
		{:else}
			<span class="sj-when-next" data-slot="scheduled-job-next">{view.next}</span>
		{/if}
	</div>
	<span class="sj-switch" data-slot="scheduled-job-switch-cell">
		<Tooltip text={switchTip}>
			{#snippet child({ props })}
				<span {...props} class="sj-tip">
					<Switch
						bind:checked={() => shownOn, (on) => onSetEnabled?.(on)}
						disabled={switchLocked}
						aria-label="{job.label} on schedule"
						data-slot="scheduled-job-switch"
					/>
				</span>
			{/snippet}
		</Tooltip>
	</span>
	<span class="sj-run" data-slot="scheduled-job-action">
		<Tooltip text={view.runTip}>
			{#snippet child({ props })}
				<span {...props} class="sj-tip">
					<Button
						size="sm"
						variant={view.runVariant}
						disabled={view.runDisabled}
						aria-label="Run {job.label} now"
						aria-busy={view.status === 'running' || view.status === 'queued'}
						data-slot="scheduled-job-run"
						onclick={onRun}
					>
						<Play data-icon="inline-start" aria-hidden="true" />
						Run now
					</Button>
				</span>
			{/snippet}
		</Tooltip>
	</span>
	{#if open}
		<div class="sj-more" id={detailId} data-slot="scheduled-job-more">
			{#each view.alarms as alarm, i (i)}
				<p class="sj-fix" data-slot="scheduled-job-alarm">
					{#if alarm.about}
						<a class="sj-link" href={alarm.about.href}>{alarm.text}</a>
					{:else}
						{alarm.text}
					{/if}
				</p>
			{/each}
			{#if fixLine}
				<div class="sj-fix">
					<MarkdownText text={sastText(fixLine)} />
					{#if fixLinks.length > 0}
						<p class="sj-fix-links">
							{#each fixLinks as link, i (i)}
								{#if link.kind === 'link' && !link.external}
									<a class="sj-link" href={link.href}>{link.text}</a>
								{/if}
							{/each}
						</p>
					{/if}
				</div>
			{/if}
			{#if job.description}
				<div class="sj-description"><MarkdownText text={job.description} /></div>
			{/if}
			<dl class="sj-facts">
				<div>
					<dt>Window</dt>
					<dd data-slot="scheduled-job-window">{windowText}</dd>
				</div>
				<div>
					<dt>Started by</dt>
					<dd>{startedBy}</dd>
				</div>
				<div>
					<dt>Last started</dt>
					<dd>{stamp(job.last_started_at)}</dd>
				</div>
				<div>
					<dt>Last finished</dt>
					<dd>{stamp(job.last_finished_at)}</dd>
				</div>
				<div>
					<dt>Exit code</dt>
					<dd data-slot="scheduled-job-exit">{job.last_exit_code ?? '—'}</dd>
				</div>
				{#if showFailures}
					<div>
						<dt>Failures in a row</dt>
						<dd>{job.consecutive_failures}</dd>
					</div>
				{/if}
				<div>
					<dt>Runs on</dt>
					<dd title={remote ? (job.owner_machine_uuid ?? undefined) : undefined}>
						{remote ? machineLabel(job.owner_machine_name, job.owner_machine_uuid) : 'this machine'}
					</dd>
				</div>
			</dl>
			<p class="sj-output-title">
				Output
				{#if howTo}
					<Tooltip text={howTo}>
						{#snippet child({ props })}
							<button
								{...props}
								type="button"
								class="sj-howto"
								data-slot="scheduled-job-howto"
								aria-label="How to run {job.label} by hand"
							>
								<Info class="size-3.5" aria-hidden="true" />
							</button>
						{/snippet}
					</Tooltip>
				{/if}
			</p>
			{#if job.last_output_tail}
				<!-- A scroll region must be reachable by keyboard to be read. -->
				<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
				<pre
					class="sj-output"
					tabindex="0"
					data-slot="scheduled-job-output">{#each fixSegments(job.last_output_tail) as part, i (i)}{#if part.kind === 'link' && !part.external}<a
								class="sj-link"
								href={part.href}>{part.text}</a
							>{:else}{part.text}{/if}{/each}</pre>
			{:else}
				<p class="sj-description">No output was captured.</p>
			{/if}
		</div>
	{/if}
</li>

<style>
	.sj-row {
		position: relative;
		display: grid;
		grid-template-columns: minmax(8.5rem, min-content) minmax(0, 1fr) auto auto;
		align-items: center;
		column-gap: var(--space-3);
		row-gap: var(--space-1);
		margin: 0;
		padding: var(--space-2) 0;
		list-style: none;
	}
	.sj-row::before {
		content: '';
		position: absolute;
		inset-block-start: 0;
		inset-inline: calc(-1 * var(--space-3));
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.sj-row:first-child::before {
		display: none;
	}
	.sj-name-cell {
		grid-column: 1 / 3;
		grid-row: 1;
		justify-self: start;
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		min-inline-size: 0;
		margin-inline-start: calc(-1 * var(--space-2));
	}
	.sj-loop-link {
		padding-inline: var(--space-2);
		color: var(--text-3);
		font-size: var(--text-xs);
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.sj-loop-link:hover {
		color: var(--text-1);
	}
	/* Row actions show on hover or keyboard focus; Run now stays on a row that asks for a look. */
	.sj-row:not(:hover, :focus-within) .sj-loop-link,
	.sj-row:not(:hover, :focus-within, [data-attention]) .sj-run {
		opacity: 0;
	}
	.sj-loop-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.sj-name {
		min-inline-size: 0;
		padding: var(--space-1) var(--space-2);
		border: none;
		background: transparent;
		color: var(--text-1);
		font: inherit;
		font-size: var(--text-sm);
		font-weight: var(--weight-medium);
		text-align: left;
		overflow-wrap: anywhere;
		cursor: pointer;
	}
	.sj-name:hover,
	.sj-row[data-open] .sj-name {
		background: var(--surface-2);
	}
	.sj-row[data-open] .sj-name {
		color: var(--text-strong);
	}
	.sj-name:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
	.sj-switch {
		grid-column: 3;
		grid-row: 1;
		display: flex;
		justify-content: center;
	}
	.sj-run {
		grid-column: 4;
		grid-row: 1;
		display: flex;
		justify-content: flex-end;
	}
	.sj-tip {
		display: inline-flex;
	}
	/*
	 * The job's own status over its worker's, when that needs a look. Every row reserves the longest
	 * worker label (24 characters, see workerStatus.ts) in the marks' font, so a mark appearing or
	 * changing on a poll moves nothing.
	 */
	.sj-status {
		grid-column: 1;
		grid-row: 2;
		align-self: start;
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-1);
		min-inline-size: calc(24ch + 12px + var(--space-1));
		/* Two marks' height always, so the job mark keeps the upper line whether a worker mark shows. */
		min-block-size: calc(2lh + var(--space-1));
		font-family: var(--font-mono, monospace);
		font-size: var(--text-sm);
		line-height: var(--leading-tight);
	}
	.sj-status-tip {
		display: inline-flex;
	}
	/* What an alarm is about, under the word, inside the width and the second line the cell reserves. */
	.sj-about {
		display: flex;
		gap: 1ch;
		box-sizing: border-box;
		max-inline-size: calc(24ch + 12px + var(--space-1));
		padding-inline-start: calc(12px + var(--space-1));
		color: var(--text-2);
		white-space: nowrap;
	}
	.sj-about-link {
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.sj-when {
		grid-column: 2 / -1;
		grid-row: 2;
		display: flex;
		flex-direction: column;
		min-inline-size: 0;
		font-size: var(--text-sm);
		font-variant-numeric: tabular-nums;
		line-height: var(--leading-body);
	}
	.sj-when-streak {
		color: var(--text-strong);
		white-space: nowrap;
	}
	.sj-when-last {
		color: var(--text-2);
	}
	.sj-when-next {
		min-block-size: calc(var(--text-sm) * var(--leading-body));
		color: var(--text-3);
	}
	.sj-error {
		color: var(--status-danger-fg);
		overflow-wrap: anywhere;
	}
	.sj-lane-cell {
		grid-column: 1 / -1;
		grid-row: 3;
		min-inline-size: 0;
	}
	.sj-more {
		grid-column: 1 / -1;
		grid-row: 4;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--space-2) 0 var(--space-3);
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.sj-fix,
	.sj-description,
	.sj-output-title {
		margin: 0;
		font-size: var(--text-sm);
		line-height: var(--leading-body);
		overflow-wrap: anywhere;
	}
	.sj-fix {
		color: var(--text-1);
		font-weight: var(--weight-medium);
	}
	.sj-fix-links {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		margin: var(--space-1) 0 0;
	}
	.sj-link {
		color: inherit;
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.sj-description {
		color: var(--text-2);
	}
	.sj-facts {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: var(--space-2) var(--space-4);
		margin: 0;
		font-size: var(--text-sm);
	}
	.sj-facts dt {
		color: var(--text-3);
	}
	.sj-facts dd {
		margin: 0;
		color: var(--text-1);
		font-family: var(--font-mono);
		overflow-wrap: anywhere;
	}
	.sj-output-title {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		color: var(--text-3);
	}
	.sj-howto {
		display: inline-flex;
		padding: 0;
		border: none;
		background: transparent;
		color: var(--text-3);
		cursor: pointer;
	}
	.sj-howto:hover,
	.sj-howto:focus-visible {
		color: var(--text-strong);
	}
	.sj-output {
		margin: 0;
		padding: var(--space-2) var(--space-3);
		max-height: 18rem;
		overflow: auto;
		background: var(--surface-bg);
		border: var(--hairline) solid var(--border-subtle);
		color: var(--text-1);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		line-height: var(--leading-body);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.sj-output:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}

	@container (min-width: 64rem) {
		.sj-row {
			grid-column: 1 / -1;
			grid-template-columns: subgrid;
			row-gap: 0;
		}
		.sj-name-cell {
			grid-column: 1;
			grid-row: 1;
			justify-self: stretch;
			align-self: start;
			align-items: stretch;
		}
		.sj-status {
			grid-column: 2;
			grid-row: 1;
			align-self: center;
		}
		.sj-lane-cell {
			grid-column: 3;
			grid-row: 1;
		}
		.sj-when {
			grid-column: 4;
			grid-row: 1;
		}
		.sj-switch {
			grid-column: 5;
			grid-row: 1;
			inline-size: auto;
		}
		.sj-run {
			grid-column: 6;
			grid-row: 1;
			inline-size: auto;
		}
		.sj-more {
			grid-row: 2;
		}
	}
</style>
