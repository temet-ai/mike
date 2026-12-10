<script lang="ts">
	import { onMount } from 'svelte';
	import { CircleCheck, CircleX } from '@lucide/svelte';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import CopyIconButton from '$lib/components/shared/CopyIconButton.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import * as DataTable from '$lib/components/ui/data-table';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import type { MachineNow } from '$lib/api/state';
	import { capabilityName } from '$lib/machineCapabilities';
	import { formatClockAbsolute, formatRelative, formatSpan } from '$lib/time';

	interface Props {
		machines: MachineNow[];
		/** Epoch ms; the page ticks it so heartbeat ages stay current between fetches. */
		now: number;
	}

	let { machines, now }: Props = $props();

	const COLUMNS: DataTable.DataTableColumn[] = [
		{ key: 'machine', label: 'Machine' },
		{ key: 'up', label: 'Up' },
		{ key: 'heartbeat', label: 'Heartbeat', align: 'end' },
		{ key: 'build', label: 'Build' },
		{ key: 'roles', label: 'Roles' },
		{ key: 'caps', label: 'Capabilities' },
		{ key: 'sidecar', label: 'Sidecar' }
	];

	let open = $state<Record<string, boolean>>({});

	const sorted = $derived(
		[...machines].sort(
			(a, b) => a.name.localeCompare(b.name) || a.machine_uuid.localeCompare(b.machine_uuid)
		)
	);

	const majoritySha = $derived.by(() => {
		const counts = new Map<string, number>();
		for (const m of machines) {
			if (m.up && m.build_sha) counts.set(m.build_sha, (counts.get(m.build_sha) ?? 0) + 1);
		}
		let best: string | null = null;
		let bestCount = 0;
		for (const [sha, n] of counts) {
			if (n > bestCount) {
				best = sha;
				bestCount = n;
			}
		}
		return best;
	});

	function ageSecs(m: MachineNow): number | null {
		if (!m.heartbeat_at) return null;
		return Math.max(0, (now - Date.parse(m.heartbeat_at)) / 1000);
	}

	function entries(m: MachineNow) {
		return Object.entries(m.capabilities)
			.map(([key, state]) => ({ key, name: capabilityName(key), state }))
			.sort((a, b) => Number(a.state.ok) - Number(b.state.ok) || a.name.localeCompare(b.name));
	}

	function failed(m: MachineNow) {
		return entries(m).filter((e) => !e.state.ok);
	}

	function openFromHash(): void {
		const name = decodeURIComponent(window.location.hash.slice(1));
		if (!name) return;
		const hit = machines.find((m) => m.name === name);
		if (!hit) return;
		open[hit.machine_uuid] = true;
		queueMicrotask(() => document.getElementById(name)?.scrollIntoView({ block: 'center' }));
	}

	onMount(() => {
		openFromHash();
		window.addEventListener('hashchange', openFromHash);
		return () => window.removeEventListener('hashchange', openFromHash);
	});
</script>

<DataTable.DataTable label="Machines" columns={COLUMNS}>
	<tbody>
		{#each sorted as m (m.machine_uuid)}
			{@const expanded = open[m.machine_uuid] === true}
			{@const age = ageSecs(m)}
			{@const bad = failed(m)}
			{@const okCount = Object.keys(m.capabilities).length - bad.length}
			<DataTable.DataTableRow id={m.name} data-machine={m.name}>
				<DataTable.DataTableCell>
					<button
						type="button"
						class="mt-name"
						aria-expanded={expanded}
						aria-controls={`machine-detail-${m.machine_uuid}`}
						onclick={() => (open[m.machine_uuid] = !expanded)}
					>
						<DisclosureMarker open={expanded} size={10} />
						<span class="entity-name mt-strong">{m.name}</span>
					</button>
					{#if m.host_name && m.host_name !== m.name}
						<div class="mt-dim">{m.host_name}</div>
					{/if}
				</DataTable.DataTableCell>
				<DataTable.DataTableCell>
					{#if m.up}
						<StatusMark tone="success" icon={CircleCheck} label="up" />
					{:else}
						<StatusMark tone="danger" icon={CircleX} label="down" />
					{/if}
					{#if m.up_basis === 'lease' || m.up_basis === 'calls'}
						<Tooltip
							text="This machine runs a build from before heartbeats; up is judged from its worker lease or its model calls in the last 15 minutes"
						>
							<span class="mt-dim">{m.up_basis === 'lease' ? 'by lease' : 'by recent calls'}</span>
						</Tooltip>
					{/if}
				</DataTable.DataTableCell>
				<DataTable.DataTableCell align="end" mono>
					{#if age === null}
						<Tooltip text="No heartbeat recorded"><span class="mt-none">—</span></Tooltip>
					{:else}
						{formatSpan(age)} ago
					{/if}
				</DataTable.DataTableCell>
				<DataTable.DataTableCell class="mt-nowrap">
					{@const differs = !!(m.build_sha && majoritySha && m.build_sha !== majoritySha)}
					{#if m.build_version && m.build_sha}
						<a
							class="mt-link mt-mono"
							class:mt-warn={differs}
							href={`https://github.com/temet-ai/mike/commit/${m.build_sha}`}
							title={differs
								? `commit ${m.build_sha}, not the build most machines run`
								: `commit ${m.build_sha}`}
							target="_blank"
							rel="noopener noreferrer"
						>
							{m.build_version}
						</a>
					{:else if m.build_version}
						<span class="mt-mono">{m.build_version}</span>
					{:else}
						<span class="mt-none">—</span>
					{/if}
				</DataTable.DataTableCell>
				<DataTable.DataTableCell mono>
					{#if m.roles.length}{m.roles.join(', ')}{:else}<span class="mt-none">—</span>{/if}
				</DataTable.DataTableCell>
				<DataTable.DataTableCell>
					{#if !m.caps_known}
						<span class="mt-none">not checked yet</span>
					{:else}
						{okCount} of {Object.keys(m.capabilities).length} ok
						{#if bad.length}
							<span class="mt-danger">
								{bad.length} failed: {bad.map((b) => b.name).join(', ')}
							</span>
						{/if}
					{/if}
				</DataTable.DataTableCell>
				<DataTable.DataTableCell class="mt-nowrap">
					{#if m.sidecar_up && m.sidecar_version}
						<span class="mt-mono">{m.sidecar_version}</span>
					{:else if m.sidecar_seen_at}
						<span class="mt-warn">last seen {formatRelative(m.sidecar_seen_at, now)}</span>
					{:else}
						<span class="mt-none">—</span>
					{/if}
				</DataTable.DataTableCell>
			</DataTable.DataTableRow>
			{#if expanded}
				<DataTable.DataTableRow id={`machine-detail-${m.machine_uuid}`}>
					<DataTable.DataTableCell colspan={7} class="mt-detail-cell">
						<div class="mt-detail">
							<section class="mt-col">
								<h4 class="panel-subhd">Capabilities</h4>
								{#if !m.caps_known}
									<p class="mt-none">not checked yet</p>
								{:else}
									{@const badList = entries(m).filter((e) => !e.state.ok)}
									{@const okList = entries(m).filter((e) => e.state.ok)}
									{#if badList.length}
										<ul class="mt-caps">
											{#each badList as c (c.key)}
												<li>
													<StatusMark tone="danger" icon={CircleX} label="failed" />
													<span class="mt-mono">{c.name}</span>
													{#if c.state.detail}<span class="mt-detail-text">
															— {c.state.detail}
														</span>{/if}
													<span class="mt-dim">since {formatClockAbsolute(c.state.since)}</span>
												</li>
											{/each}
										</ul>
									{/if}
									{#if okList.length}
										<div class="mt-ok">
											<span class="mt-dim mt-ok-label">OK</span>
											<span class="mt-mono mt-ok-names">
												{#each okList as c, i (c.key)}
													<span title={`since ${formatClockAbsolute(c.state.since)}`}>
														{c.name}{i < okList.length - 1 ? ',' : ''}
													</span>{' '}
												{/each}
											</span>
										</div>
									{/if}
								{/if}
							</section>
							<section class="mt-col">
								<h4 class="panel-subhd">This machine</h4>
								<dl class="mt-facts">
									<dt>Name from</dt>
									<dd>{m.name_source}</dd>
									<dt>Host</dt>
									<dd>{m.host_name ?? '—'}</dd>
									<dt>Started</dt>
									<dd>{m.started_at ? formatClockAbsolute(m.started_at) : '—'}</dd>
									<dt>Boot</dt>
									<dd class="mt-mono">{m.boot_id ?? '—'}</dd>
									<dt>Machine id</dt>
									<dd class="mt-nowrap">
										<span class="mt-mono">{m.machine_uuid}</span>
										<CopyIconButton getText={() => m.machine_uuid} label="Copy machine id" />
									</dd>
									<dt>Sidecar seen</dt>
									<dd>{m.sidecar_seen_at ? formatClockAbsolute(m.sidecar_seen_at) : '—'}</dd>
								</dl>
							</section>
						</div>
					</DataTable.DataTableCell>
				</DataTable.DataTableRow>
			{/if}
		{/each}
	</tbody>
</DataTable.DataTable>

<style>
	.mt-name {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		padding: 0;
		border: 0;
		background: transparent;
		font: inherit;
		color: inherit;
		cursor: pointer;
		text-align: left;
	}
	.mt-name:focus-visible,
	.mt-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.mt-strong {
		color: var(--text-strong);
	}
	.mt-dim {
		white-space: nowrap;
		font-size: var(--text-xs);
		color: var(--text-3);
		margin-left: var(--space-1);
	}
	div.mt-dim {
		margin-left: calc(10px + var(--space-2));
	}
	.mt-nowrap {
		white-space: nowrap;
	}
	.mt-none {
		color: var(--text-3);
	}
	.mt-mono {
		font-family: var(--font-mono, monospace);
	}
	.mt-warn {
		color: var(--status-warning-fg);
	}
	.mt-danger {
		color: var(--status-danger-fg);
		margin-left: var(--space-1);
	}
	.mt-link {
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	:global(.mt-nowrap) {
		white-space: nowrap;
	}
	:global(.mt-detail-cell) {
		background: var(--surface-1);
		padding: var(--space-3) var(--space-4) !important;
	}
	.mt-detail {
		display: grid;
		grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
		gap: var(--space-6);
	}
	.mt-col {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
	}
	.mt-col h4 {
		margin: 0;
	}
	.mt-ok {
		display: flex;
		gap: var(--space-3);
		align-items: baseline;
		font-size: var(--text-sm);
	}
	.mt-ok-label {
		margin-left: 0;
	}
	.mt-ok-names {
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.mt-caps {
		margin: 0;
		padding: 0;
		list-style: none;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		font-size: var(--text-sm);
	}
	.mt-caps :global(.status-mark) {
		line-height: inherit;
	}
	.mt-caps li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.mt-detail-text {
		color: var(--text-2);
		font-family: var(--font-sans, inherit);
		overflow-wrap: anywhere;
	}
	.mt-facts {
		display: grid;
		grid-template-columns: max-content 1fr;
		gap: var(--space-1) var(--space-3);
		margin: 0;
		font-size: var(--text-sm);
	}
	.mt-facts dt {
		color: var(--text-2);
	}
	.mt-facts dd {
		margin: 0;
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
</style>
