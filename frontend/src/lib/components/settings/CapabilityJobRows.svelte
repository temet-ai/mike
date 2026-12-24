<script lang="ts">
	import { formatSastStamp } from '$lib/time';
	import { localiseUtc } from './capabilityTime';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import { getScheduledJobs } from '$lib/api/scheduledJobs';
	import { leaseJobName } from './leaseJobNames';
	import { leaseReport, formatHeartbeat, parseJobsDetail } from './capabilityJobs';

	interface Props {
		kind: 'lease' | 'jobs';
		detail: string;
		fix: string;
	}

	const { kind, detail, fix }: Props = $props();

	const {
		entries: lease,
		problems,
		reasons,
		notKnown
	} = $derived(leaseReport(kind === 'lease' ? detail : ''));
	let scheduledNames = $state<ReadonlyMap<string, string>>(new Map());
	let ownName = $state('This machine');
	$effect(() => {
		if (kind !== 'lease') return;
		void getScheduledJobs()
			.then((res) => {
				scheduledNames = new Map(res.jobs.map((job) => [job.id, job.label]));
				if (res.machine_name) ownName = res.machine_name;
			})
			.catch(() => {
				// Without the scheduled names the rows read their keys in sentence case.
			});
	});
	const ownJobs = $derived(lease.filter((entry) => entry.machine === null));
	/** The jobs other machines hold, one group per machine, in the order the server lists them. */
	const otherMachines = $derived.by(() => {
		const machines = [...new Set(lease.flatMap((e) => (e.machine === null ? [] : [e.machine])))];
		return machines.map((machine) => ({
			machine,
			entries: lease.filter((e) => e.machine === machine)
		}));
	});
	const jobs = $derived(kind === 'jobs' ? parseJobsDetail(detail, fix) : []);

	let ownOpen = $state(false);
	let machineOpen = $state<Record<string, boolean>>({});
	let jobOpen = $state<Record<string, boolean>>({});

	const STATUS_TEXT = {
		failing: 'Failing',
		alarm: 'Raised an alarm',
		ok: 'Succeeded',
		elsewhere: 'Runs elsewhere',
		not_admitted: 'Not admitted',
		other: 'No run yet'
	} as const;
</script>

{#if lease.length === 0 && problems.size === 0 && jobs.length === 0}
	<p class="cj-raw">{localiseUtc(detail)}</p>
	{#if fix}<p class="cj-fix">
			<span class="cj-fix-lead">Fix:</span>
			{localiseUtc(fix)}
		</p>{/if}
{:else}
	<div class="cj" data-slot="capability-job-rows">
		{#if kind === 'lease'}
			{#if notKnown}
				<p class="cj-note">Role status is {localiseUtc(notKnown)}</p>
			{/if}
			{#each problems as [job, status] (job)}
				{@const reason = reasons.get(job)}
				<div class="cj-line cj-group">
					<span class="cj-name">{leaseJobName(job, scheduledNames)}</span>
					<span class="cj-value cj-stale">{status}</span>
					{#if reason}
						<span class="cj-reason">{localiseUtc(reason)}</span>
					{/if}
				</div>
			{/each}
			{#if ownJobs.length > 0}
				<button
					type="button"
					class="cj-line cj-toggle cj-group"
					aria-expanded={ownOpen}
					onclick={() => (ownOpen = !ownOpen)}
				>
					<span class="cj-name"><DisclosureMarker open={ownOpen} size={12} /> {ownName}</span>
					<span class="cj-value">{ownJobs.length} {ownJobs.length === 1 ? 'job' : 'jobs'}</span>
				</button>
				{#if ownOpen}
					<p class="cj-raw cj-prose">
						{ownJobs.map((entry) => leaseJobName(entry.job, scheduledNames)).join(', ')}
					</p>
				{/if}
			{/if}
			{#each otherMachines as group (group.machine)}
				<button
					type="button"
					class="cj-line cj-toggle cj-group"
					aria-expanded={machineOpen[group.machine] === true}
					onclick={() => (machineOpen[group.machine] = !machineOpen[group.machine])}
				>
					<span class="cj-name">
						<DisclosureMarker open={machineOpen[group.machine] === true} size={12} />
						Machine {group.machine}
					</span>
					<span class="cj-value">
						{group.entries.length}
						{group.entries.length === 1 ? 'job' : 'jobs'}
					</span>
				</button>
				{#if machineOpen[group.machine]}
					{#each group.entries as entry (entry.job)}
						<div class="cj-line cj-lease">
							<Tooltip text={entry.job}>
								{#snippet child({ props })}
									<span {...props} class="cj-name cj-indent">
										{leaseJobName(entry.job, scheduledNames)}
									</span>
								{/snippet}
							</Tooltip>
							<span class="cj-value">
								{formatHeartbeat(entry.heartbeatSeconds ?? 0)}
							</span>
						</div>
					{/each}
				{/if}
			{/each}
		{:else}
			{#each jobs as job (job.name)}
				<button
					type="button"
					class="cj-line cj-toggle cj-job"
					aria-expanded={jobOpen[job.name] === true}
					onclick={() => (jobOpen[job.name] = !jobOpen[job.name])}
				>
					<span class="cj-name">
						<DisclosureMarker open={jobOpen[job.name] === true} size={12} />
						{job.name}
					</span>
					<span
						class="cj-value cj-status"
						class:cj-stale={job.status === 'alarm'}
						class:cj-failing={job.status === 'failing'}
					>
						{STATUS_TEXT[job.status]}
					</span>
					<span class="cj-value cj-time">
						{job.finishedAt ? formatSastStamp(job.finishedAt) : ''}
					</span>
				</button>
				{#if jobOpen[job.name]}
					{#each job.alarms as alarm, i (i)}
						<p class="cj-raw" data-slot="capability-job-alarm">
							{#if alarm.about}
								<a class="cj-link" href={alarm.about.href}>{alarm.text}</a>
							{:else}
								{alarm.text}
							{/if}
						</p>
					{:else}
						<p class="cj-raw">{localiseUtc(job.text)}</p>
					{/each}
					{#if job.status === 'failing' && job.fix}
						<p class="cj-fix">
							<span class="cj-fix-lead">Fix:</span>
							{localiseUtc(job.fix)}
						</p>
					{/if}
				{/if}
			{/each}
		{/if}
	</div>
{/if}

<style>
	.cj {
		display: flex;
		flex-direction: column;
		gap: 2px;
		margin-top: var(--space-1);
	}
	.cj-line {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto auto;
		align-items: baseline;
		column-gap: var(--space-3);
		padding: 3px 0;
		border: 0;
		background: transparent;
		text-align: left;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-2);
	}
	.cj-toggle {
		cursor: pointer;
	}
	.cj-toggle:hover {
		color: var(--text-strong);
	}
	.cj-toggle:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.cj-group {
		grid-template-columns: minmax(0, 1fr) auto;
		width: 100%;
		margin-top: var(--space-1);
		color: var(--text-1);
	}
	.cj-indent {
		padding-left: var(--space-4);
	}
	.cj-lease {
		grid-template-columns: minmax(0, 1fr) 5.5rem;
	}
	.cj-job {
		grid-template-columns: minmax(0, 1fr) auto 8.5rem;
	}
	.cj-time {
		text-align: right;
	}
	/* On a phone the job name has its own line and the status and time sit under it. */
	@container (max-width: 520px) {
		.cj-job {
			grid-template-columns: auto minmax(0, 1fr);
			grid-template-areas:
				'name name'
				'status time';
		}
		.cj-job .cj-name {
			grid-area: name;
		}
		.cj-job .cj-status {
			grid-area: status;
			padding-left: var(--space-4);
		}
		.cj-job .cj-time {
			grid-area: time;
		}
	}
	.cj-name {
		display: inline-flex;
		align-items: baseline;
		gap: var(--space-1);
		min-width: 0;
		overflow-wrap: anywhere;
		color: var(--text-1);
	}
	.cj-raw.cj-prose {
		font-family: inherit;
	}
	.cj-value {
		white-space: nowrap;
		font-variant-numeric: tabular-nums;
		color: var(--text-3);
	}
	.cj-reason {
		grid-column: 1 / -1;
		color: var(--text-2);
		line-height: 1.55;
		overflow-wrap: anywhere;
	}
	.cj-note {
		margin: var(--space-1) 0 0;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-2);
		line-height: 1.55;
	}
	.cj-stale {
		color: var(--status-warning-fg);
	}
	.cj-failing {
		color: var(--status-danger-fg);
	}
	.cj-raw {
		margin: 0;
		padding: var(--space-2) 0 var(--space-2) var(--space-4);
		font-family: var(--font-mono);
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-2);
		line-height: 1.55;
		overflow-wrap: anywhere;
	}
	.cj-link {
		color: inherit;
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.cj-fix {
		margin: 0;
		padding-left: var(--space-4);
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--status-warning-fg);
		line-height: 1.55;
		overflow-wrap: anywhere;
	}
	.cj-fix-lead {
		font-weight: 600;
	}
</style>
