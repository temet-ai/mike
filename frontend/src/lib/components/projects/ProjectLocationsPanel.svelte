<script lang="ts">
	import { FolderTree } from '@lucide/svelte';
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import FilteredEmptyState from '$lib/components/shared/FilteredEmptyState.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import * as DataTable from '$lib/components/ui/data-table';
	import { ApiError } from '$lib/api';
	import {
		getProjectState,
		type BreakdownRow,
		type CheckKind,
		type InstructionFile,
		type InstructionKind,
		type LocationState,
		type ProjectState
	} from '$lib/api/state';
	import { formatBytes } from '$lib/format';
	import { formatClockAbsolute } from '$lib/time';

	interface Props {
		selector: string;
	}

	let { selector }: Props = $props();

	const sectionKey = $derived(`project:${selector}:locations-open`);

	let data = $state<ProjectState | null>(null);
	let loading = $state(false);
	let error = $state<string | null>(null);
	let open = $state<Record<string, boolean>>({});
	let loadedFor: string | null = null;

	async function load(id: string): Promise<void> {
		loading = true;
		error = null;
		try {
			const result = await getProjectState(id);
			if (id !== selector) return;
			data = result;
		} catch (err) {
			if (id !== selector) return;
			error = err instanceof ApiError ? err.message : String(err);
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		const id = selector;
		if (loadedFor === id) return;
		loadedFor = id;
		void load(id);
	});

	const CHECKS: { kind: CheckKind; label: string }[] = [
		{ kind: 'test', label: 'Test' },
		{ kind: 'build', label: 'Build' },
		{ kind: 'lint', label: 'Lint' }
	];

	const LOCATION_COLUMNS: DataTable.DataTableColumn[] = $derived([
		{ key: 'machine', label: 'Machine' },
		{ key: 'folder', label: 'Folder' },
		{ key: 'branch', label: 'Default branch' },
		{
			key: 'sessions',
			label: 'Sessions',
			align: 'end',
			tooltip: `Sessions placed here in the last ${data?.window_days ?? 30} days; live ones in brackets`
		},
		{ key: 'files', label: 'Instruction files' }
	]);

	const KIND_ORDER: InstructionKind[] = ['claude_md', 'agents_md', 'rule', 'agent', 'skill'];
	const KIND_LABEL: Record<InstructionKind, string> = {
		claude_md: 'CLAUDE.md',
		agents_md: 'AGENTS.md',
		rule: 'Rules',
		agent: 'Agents',
		skill: 'Skills'
	};

	const BUCKET_ORDER = ['located', 'unresolved', 'operator'];
	const BUCKET_WORDS: Record<string, string> = {
		located: 'Placed',
		unresolved: 'Not placed',
		operator: 'Set by you'
	};
	const REASON_WORDS: Record<string, Record<string, string>> = {
		located: {
			placed: 'in its folder',
			placed_by_parent_or_home: 'by a parent or home folder',
			misplaced: 'in the wrong location',
			gone_location: 'its location is gone',
			no_cwd: 'no working folder recorded'
		},
		unresolved: {
			no_machine: 'no machine recorded',
			no_cwd: 'no working folder recorded',
			placed_by_parent_or_home: 'a parent or home folder could place it',
			under_known_location: 'inside a known location',
			transient_folder: 'temporary folder',
			other: 'other'
		},
		operator: { assigned: 'assigned by you' }
	};

	function reasonWords(row: BreakdownRow): string {
		return REASON_WORDS[row.bucket]?.[row.reason] ?? row.reason.replaceAll('_', ' ');
	}

	function bucketRank(bucket: string): number {
		const i = BUCKET_ORDER.indexOf(bucket);
		return i === -1 ? BUCKET_ORDER.length : i;
	}

	const locations = $derived.by(() => {
		if (!data) return [];
		const all = data.project.locations;
		const byName = (a: LocationState, b: LocationState) =>
			a.machine_name.localeCompare(b.machine_name) || a.root_path.localeCompare(b.root_path);
		return [
			...all.filter((l) => l.gone_at === null).sort(byName),
			...all.filter((l) => l.gone_at !== null).sort(byName)
		];
	});
	const liveCount = $derived(locations.filter((l) => l.gone_at === null).length);
	const machineCount = $derived(
		new Set(locations.filter((l) => l.gone_at === null).map((l) => l.machine_uuid)).size
	);

	function sessionsFor(uuid: string): { sessions: number; live: number } {
		const hit = data?.sessions_by_location.find((s) => s.location_uuid === uuid);
		return { sessions: hit?.sessions ?? 0, live: hit?.live_sessions ?? 0 };
	}

	function parentPath(l: LocationState): string | null {
		if (!l.parent_location_uuid) return null;
		return locations.find((p) => p.location_uuid === l.parent_location_uuid)?.root_path ?? null;
	}

	function filesByKind(l: LocationState): { kind: InstructionKind; files: InstructionFile[] }[] {
		return KIND_ORDER.map((kind) => ({
			kind,
			files: l.instruction_files
				.filter((f) => f.kind === kind)
				.sort((a, b) => a.rel_path.localeCompare(b.rel_path))
		})).filter((g) => g.files.length > 0);
	}

	function fileSummary(l: LocationState): string {
		return filesByKind(l)
			.map(({ kind, files }) => {
				if (kind === 'claude_md' || kind === 'agents_md') return KIND_LABEL[kind];
				const word = kind === 'rule' ? 'rules' : kind === 'agent' ? 'agents' : 'skills';
				return `${files.length} ${word}`;
			})
			.join(', ');
	}

	const placement = $derived(
		data
			? [...data.placement_by_machine]
					.sort((a, b) => a.machine_name.localeCompare(b.machine_name))
					.map((m) => ({
						...m,
						rows: [...m.rows].sort(
							(a, b) =>
								bucketRank(a.bucket) - bucketRank(b.bucket) || a.reason.localeCompare(b.reason)
						)
					}))
			: []
	);
</script>

<SectionCard
	title="Locations"
	titleIcon={FolderTree}
	ariaLabel="Project locations"
	collapsible
	bordered={false}
	{sectionKey}
	titleTooltip="The folders this project lives in on each machine, read from mike's project state."
>
	{#snippet headerActions()}
		{#if data}
			<span class="pl-meta" data-slot="project-locations-summary">
				{liveCount} locations · {machineCount} machines
			</span>
		{/if}
	{/snippet}
	<div class="pl-body" data-slot="project-locations-panel">
		{#if loading && !data}
			<div class="pl-skeleton" aria-hidden="true">
				<div class="pl-skel-row"></div>
				<div class="pl-skel-row pl-skel-row--short"></div>
			</div>
		{/if}
		{#if error}
			<LoadErrorBanner
				title="Couldn't load this project's locations"
				detail={error}
				onRetry={() => void load(selector)}
			/>
		{:else if data}
			{#if locations.length === 0}
				<FilteredEmptyState
					icon={FolderTree}
					filtered={false}
					emptyText="No locations recorded"
					emptySubtext="A location is recorded when a session starts in this project's folder."
					filteredText=""
				/>
			{:else}
				<DataTable.DataTable label="Locations" columns={LOCATION_COLUMNS}>
					<tbody>
						{#each locations as l (l.location_uuid)}
							{@const expanded = open[l.location_uuid] === true}
							{@const gone = l.gone_at !== null}
							{@const counts = sessionsFor(l.location_uuid)}
							{@const parent = parentPath(l)}
							<DataTable.DataTableRow>
								<DataTable.DataTableCell tone={gone ? 'quiet' : undefined}>
									<button
										type="button"
										class="pl-name"
										aria-expanded={expanded}
										aria-controls={`location-detail-${l.location_uuid}`}
										onclick={() => (open[l.location_uuid] = !expanded)}
									>
										<DisclosureMarker open={expanded} size={10} />
										<span class="entity-name">{l.machine_name}</span>
									</button>
								</DataTable.DataTableCell>
								<DataTable.DataTableCell mono tone={gone ? 'quiet' : undefined}>
									{l.root_path}
									{#if parent}<div class="pl-dim pl-parent">inside {parent}</div>{/if}
								</DataTable.DataTableCell>
								<DataTable.DataTableCell mono tone={gone ? 'quiet' : undefined}>
									{#if gone}gone {formatClockAbsolute(
											l.gone_at
										)}{:else if l.default_branch}{l.default_branch}{:else}<span class="pl-none">
											—
										</span>{/if}
								</DataTable.DataTableCell>
								<DataTable.DataTableCell align="end" mono tone={gone ? 'quiet' : undefined}>
									{counts.sessions}{#if counts.live > 0}<span class="pl-dim pl-live">
											({counts.live} live)
										</span>{/if}
								</DataTable.DataTableCell>
								<DataTable.DataTableCell tone={gone ? 'quiet' : undefined}>
									{#if fileSummary(l)}{fileSummary(l)}{:else}<span class="pl-none">—</span>{/if}
								</DataTable.DataTableCell>
							</DataTable.DataTableRow>
							{#if expanded}
								<DataTable.DataTableRow id={`location-detail-${l.location_uuid}`}>
									<DataTable.DataTableCell colspan={5} class="pl-detail-cell">
										{#if l.holds_projects}
											<p class="pl-dim pl-holds">Other projects live inside this folder.</p>
										{/if}
										{#if l.instruction_files.length === 0}
											<p class="pl-none">No instruction files recorded</p>
										{/if}
										<div class="pl-files">
											{#each filesByKind(l).filter((g) => g.kind === 'claude_md' || g.kind === 'agents_md') as group (group.kind)}
												{#each group.files as f (f.rel_path)}
													<div class="pl-file-group pl-single">
														<Tooltip text={`sha256 ${f.sha256}`}>
															<span class="pl-mono">{f.rel_path}</span>
														</Tooltip>
														<span class="pl-dim">{formatBytes(f.bytes)}</span>
													</div>
												{/each}
											{/each}
											{#each filesByKind(l).filter((g) => g.kind !== 'claude_md' && g.kind !== 'agents_md') as group (group.kind)}
												<div class="pl-file-group">
													<div class="panel-subhd">
														{KIND_LABEL[group.kind]} ({group.files.length})
													</div>
													<ul>
														{#each group.files as f (f.rel_path)}
															<li>
																<Tooltip text={`sha256 ${f.sha256}`}>
																	<span class="pl-mono">{f.rel_path}</span>
																</Tooltip>
																<span class="pl-dim">{formatBytes(f.bytes)}</span>
															</li>
														{/each}
													</ul>
												</div>
											{/each}
										</div>
									</DataTable.DataTableCell>
								</DataTable.DataTableRow>
							{/if}
						{/each}
					</tbody>
				</DataTable.DataTable>
			{/if}

			<section class="pl-group">
				<div class="panel-subhd">Check commands</div>
				<dl class="pl-checks">
					{#each CHECKS as c (c.kind)}
						{@const check = data.project.checks[c.kind]}
						<div class="pl-check">
							<dt>{c.label}</dt>
							<dd>
								{#if check}
									<code class="pl-code">{check.command}</code>
									<span class="pl-dim">
										{check.set_by === 'operator' ? 'set by you' : 'set by a fleet'}
									</span>
								{:else}
									<span class="pl-none">Not set</span>
								{/if}
							</dd>
						</div>
					{/each}
				</dl>
			</section>
			<section class="pl-group">
				<div class="panel-subhd">Where sessions were placed, last {data.window_days} days</div>
				{#if placement.length === 0}
					<p class="pl-none">No sessions in the last {data.window_days} days</p>
				{:else}
					<div class="pl-placement" role="list" aria-label="Session placement by machine">
						{#each placement as m (m.machine_uuid)}
							<div class="pl-machine" role="listitem">
								<div class="panel-subhd">{m.machine_name}</div>
								<dl class="pl-lines">
									{#each m.rows as r (r.bucket + ':' + r.reason)}
										<dt>{BUCKET_WORDS[r.bucket] ?? r.bucket}</dt>
										<dd class:pl-warn={r.reason === 'misplaced'}>{reasonWords(r)}</dd>
										<dd class="pl-count">{r.sessions}</dd>
									{/each}
								</dl>
							</div>
						{/each}
					</div>
				{/if}
			</section>
		{/if}
	</div>
</SectionCard>

<style>
	.pl-meta {
		font-family: var(--font-mono, monospace);
		font-size: var(--text-caption, 11px);
		color: var(--text-3);
		white-space: nowrap;
	}
	.pl-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.pl-checks {
		display: flex;
		flex-wrap: wrap;
		column-gap: var(--space-6);
		row-gap: var(--space-1);
		margin: 0;
		font-size: var(--text-sm);
	}
	.pl-check {
		display: flex;
		gap: var(--space-3);
	}
	.pl-check dt {
		color: var(--text-2);
	}
	.pl-check dd {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.pl-placement {
		columns: 2 24rem;
		column-gap: var(--space-6);
	}
	.pl-machine {
		break-inside: avoid;
		margin-bottom: var(--space-3);
	}
	.pl-machine > :global(.panel-subhd) {
		margin-bottom: var(--space-1);
	}
	.pl-lines {
		display: grid;
		grid-template-columns: max-content 1fr max-content;
		gap: var(--space-1) var(--space-3);
		margin: 0;
		font-size: var(--text-sm);
	}
	.pl-lines dt {
		color: var(--text-2);
	}
	.pl-lines dd {
		margin: 0;
	}
	.pl-count {
		text-align: right;
		font-family: var(--font-mono, monospace);
		font-variant-numeric: tabular-nums;
	}
	.pl-group {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.pl-group > :global(.panel-subhd) {
		margin: 0;
	}
	.pl-code {
		font-family: var(--font-mono, monospace);
		background: var(--surface-code);
		border-radius: var(--r-tol);
		padding: 0 var(--space-1);
		overflow-wrap: anywhere;
	}
	.pl-dim {
		font-size: var(--text-xs);
		color: var(--text-3);
	}
	.pl-live {
		margin-left: var(--space-1);
	}
	.pl-parent {
		margin-top: var(--space-1);
	}
	.pl-none {
		color: var(--text-3);
		margin: 0;
	}
	.pl-mono {
		font-family: var(--font-mono, monospace);
		overflow-wrap: anywhere;
	}
	.pl-warn {
		color: var(--status-warning-fg);
	}
	.pl-name {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		padding: 0;
		border: 0;
		background: transparent;
		font: inherit;
		color: var(--text-strong);
		cursor: pointer;
		text-align: left;
	}
	.pl-name:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	:global(.pl-detail-cell) {
		background: var(--surface-1);
		padding: var(--space-3) var(--space-4) !important;
	}
	.pl-holds {
		margin: 0 0 var(--space-2);
	}
	.pl-files {
		columns: 3 18rem;
		column-gap: var(--space-6);
	}
	.pl-file-group {
		break-inside: avoid;
		margin-bottom: var(--space-3);
	}
	.pl-single {
		margin-bottom: var(--space-1);
		font-size: var(--text-sm);
	}
	.pl-file-group > :global(.panel-subhd) {
		margin: 0 0 var(--space-1);
	}
	.pl-file-group ul {
		margin: 0;
		padding: 0;
		list-style: none;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		font-size: var(--text-sm);
	}
	.pl-skeleton {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.pl-skel-row {
		height: 14px;
		border-radius: var(--r-tol);
		background: var(--surface-2);
	}
	.pl-skel-row--short {
		width: 60%;
	}
</style>
