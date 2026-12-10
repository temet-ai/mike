<script lang="ts">
	import { Layers, RefreshCw, TriangleAlert } from '@lucide/svelte';
	import { getContext } from 'svelte';
	import { resolve } from '$app/paths';
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import { Button } from '$lib/components/ui/button';
	import * as DataTable from '$lib/components/ui/data-table';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import { ApiError } from '$lib/api';
	import { getSessionState, type SessionState } from '$lib/api/state';
	import { COLLAPSE_STORE_KEY } from '$lib/context-keys';
	import { shortSessionId } from '$lib/format';
	import { resolveAppPath } from '$lib/resolveHref';
	import { createRetryBackoff } from '$lib/retryBackoff';
	import type { CollapseStore } from '$lib/stores/collapseState.svelte';
	import { formatClockAbsolute, formatCount, formatRelative } from '$lib/time';

	interface Props {
		sessionId: string;
		grouped?: boolean;
	}

	let { sessionId, grouped = false }: Props = $props();

	const collapseStore = getContext<CollapseStore | undefined>(COLLAPSE_STORE_KEY);
	const sectionKey = $derived(`session:${sessionId}:state-open`);
	const sectionExpanded = $derived(collapseStore ? collapseStore.isExpanded(sectionKey) : false);

	let data = $state<SessionState | null>(null);
	let loading = $state(false);
	let error = $state<string | null>(null);
	let notFound = $state(false);
	let attemptedForSession = $state<string | null>(null);
	let statusAnnouncement = $state('');

	const backoff = createRetryBackoff();

	async function load(id: string): Promise<void> {
		backoff.cancel();
		loading = true;
		error = null;
		notFound = false;
		try {
			const result = await getSessionState(id);
			if (id !== sessionId) return;
			data = result;
			backoff.succeeded();
			statusAnnouncement = `Loaded what this session holds: ${result.holds.lessons.length} lessons.`;
		} catch (err) {
			if (id !== sessionId) return;
			error = err instanceof ApiError ? err.message : String(err);
			notFound = err instanceof ApiError && err.status === 404;
			statusAnnouncement = "Couldn't load what this session holds.";
			if (!notFound) {
				backoff.failed(() => {
					if (id === sessionId) void load(id);
				});
			}
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		const id = sessionId;
		if (!sectionExpanded) return;
		if (attemptedForSession === id) return;
		attemptedForSession = id;
		backoff.reset();
		void load(id);
	});

	$effect(() => backoff.cancel);

	function reload(): void {
		backoff.reset();
		void load(sessionId);
	}

	const TOOLTIP =
		'What mike knows about this session now, read from the same state the proxy, judges and lesson delivery act on. Blocks and lessons are for the current context; a compaction or /clear starts a new one.';

	const CAUSE_WORDS: Record<string, string> = {
		first: 'when the session started',
		compacted: 'after a compaction',
		cleared: 'after /clear'
	};
	const CAUSE_SHORT: Record<string, string> = {
		first: 'first',
		compacted: 'compacted',
		cleared: 'cleared'
	};
	const CARRIED: Record<string, string> = {
		proxy: "mike's proxy",
		client: 'the client',
		context: 'already in context'
	};
	const COLUMNS: DataTable.DataTableColumn[] = [
		{ key: 'source', label: 'Source' },
		{ key: 'carrier', label: 'Carried by' },
		{ key: 'blocks', label: 'Blocks', align: 'end' },
		{
			key: 'repeats',
			label: 'Repeats',
			align: 'end',
			tooltip: 'Times a block was sent again while the context already held it'
		}
	];

	const oldestFirst = $derived(
		data
			? [...data.contexts].sort((a, b) => a.began_at.localeCompare(b.began_at) || a.id - b.id)
			: []
	);
	const contextNumber = $derived(
		data?.context ? oldestFirst.findIndex((c) => c.id === data!.context!.id) + 1 : 0
	);
	const blocks = $derived(
		data ? [...data.holds.blocks].sort((a, b) => a.source.localeCompare(b.source)) : []
	);
	const blockTotal = $derived(blocks.reduce((sum, b) => sum + b.blocks, 0));
	const actors = $derived(
		data
			? [...data.actors.calls_by_actor_24h].sort(
					(a, b) => b.count - a.count || a.name.localeCompare(b.name)
				)
			: []
	);
	const overCap = $derived(data ? data.actors.calls_24h >= data.actors.daily_call_cap : false);
</script>

<SectionCard
	title="What the session holds now"
	titleIcon={Layers}
	collapsible
	bordered={!grouped}
	{sectionKey}
	defaultCollapsed
	titleTooltip={TOOLTIP}
>
	{#snippet headerActions()}
		{#if data}
			<span class="ssp-meta" data-slot="session-state-summary">
				{data.lifecycle.lifecycle} · context {contextNumber} · {blockTotal} blocks · {data.holds
					.lessons.length} lessons
			</span>
		{/if}
	{/snippet}
	<span class="sr-only" role="status" aria-live="polite">{statusAnnouncement}</span>
	<div class="ssp-body" data-slot="session-state-panel">
		{#if loading && !data}
			<div class="ssp-skeleton" aria-hidden="true">
				<div class="ssp-skel-row"></div>
				<div class="ssp-skel-row ssp-skel-row--short"></div>
			</div>
		{/if}
		{#if error}
			{#if notFound}
				<LoadErrorBanner title="mike has no state for this session" detail={error} />
			{:else}
				<LoadErrorBanner
					title="Couldn't load what the session holds"
					detail={error}
					hint="The session state route may not be reachable yet."
					onRetry={reload}
				/>
			{/if}
		{:else if data}
			{@const s = data.session}
			{@const lc = data.lifecycle}
			<div class="ssp-grid">
				<div class="ssp-col">
					<section class="ssp-group">
						<h4 class="panel-subhd">Session</h4>
						<dl class="ssp-facts">
							<dt>Lifecycle</dt>
							<dd>
								{#if lc.lifecycle === 'ended'}
									ended {formatClockAbsolute(lc.ended_at)}
									{#if lc.ended_reason}<span class="ssp-dim">{lc.ended_reason}</span>{/if}
								{:else}
									{lc.lifecycle}
									<span class="ssp-dim">last active {formatRelative(lc.last_active_at)}</span>
								{/if}
							</dd>
							<dt>Kind</dt>
							<dd>
								{#if s.kind && s.kind_rule}
									<Tooltip text={`Set by rule ${s.kind_rule}`}>
										<span class="ssp-mono">{s.kind}</span>
									</Tooltip>
								{:else if s.kind}
									<span class="ssp-mono">{s.kind}</span>
								{:else}
									<span class="ssp-none">—</span>
								{/if}
							</dd>
							{#if s.seat_role}
								<dt>Seat</dt>
								<dd>{s.seat_role}</dd>
							{/if}
							<dt>Client</dt>
							<dd>
								{#if s.client}
									<span class="ssp-mono">{s.client} {s.client_version ?? ''}</span>
								{:else}<span class="ssp-none">—</span>{/if}
							</dd>
							<dt>Model</dt>
							<dd>
								{#if s.model}<span class="ssp-mono">{s.model}</span>{:else}<span class="ssp-none">
										—
									</span>{/if}
							</dd>
							<dt>Permission mode</dt>
							<dd>
								{#if s.permission_mode}{s.permission_mode}{:else}<span class="ssp-none">
										—
									</span>{/if}
							</dd>
							<dt>Context window</dt>
							<dd>
								{#if s.context_window !== null}{formatCount(s.context_window)} tokens{:else}<span
										class="ssp-none"
									>
										—
									</span>{/if}
							</dd>
							{#if s.parent_session_uuid}
								<dt>Parent</dt>
								<dd>
									<a
										class="ssp-link ssp-mono"
										href={resolveAppPath(`/sessions/${s.parent_session_uuid}`)}
									>
										{shortSessionId(s.parent_session_uuid)}
									</a>
								</dd>
							{/if}
							{#if data.place}
								{#if data.place.machine_name}
									<dt>Machine</dt>
									<dd>
										<a
											class="ssp-link"
											href={resolveAppPath(`/machines#${data.place.machine_name}`)}
										>
											{data.place.machine_name}
										</a>
									</dd>
								{/if}
								<dt>Location</dt>
								<dd>
									<span class="ssp-mono">{data.place.root_path ?? '—'}</span>
									{#if data.place.project_resolution}
										<span class="ssp-dim">found by {data.place.project_resolution}</span>
									{/if}
								</dd>
							{:else}
								<dt>Location</dt>
								<dd><span class="ssp-none">Not placed in a project location</span></dd>
							{/if}
						</dl>
					</section>

					<section class="ssp-group">
						<h4 class="panel-subhd">Context</h4>
						{#if data.context}
							{#if oldestFirst.length > 1}
								<ol class="ssp-contexts">
									{#each oldestFirst as c, i (c.id)}
										<li class:ssp-current={c.id === data.context.id}>
											<span>{i + 1}</span>
											<span>{formatClockAbsolute(c.began_at)}</span>
											<span>{CAUSE_SHORT[c.cause] ?? c.cause}</span>
										</li>
									{/each}
								</ol>
							{:else}
								<p class="ssp-line">
									Context {contextNumber} of {oldestFirst.length}, began
									{formatClockAbsolute(data.context.began_at)}
									{CAUSE_WORDS[data.context.cause] ?? data.context.cause}
								</p>
							{/if}
						{:else}
							<p class="ssp-none">No context recorded yet</p>
						{/if}
					</section>

					<section class="ssp-group">
						<h4 class="panel-subhd">Mike's calls, last 24 hours</h4>
						<dl class="ssp-facts">
							<dt>Model calls</dt>
							<dd>
								<span class="ssp-mono" class:ssp-warn={overCap}>
									{data.actors.calls_24h} of {data.actors.daily_call_cap}
								</span>
								{#if actors.length}
									<span class="ssp-dim">
										{actors.map((a) => `${a.name} ${a.count}`).join(' · ')}
									</span>
								{/if}
							</dd>
							<dt>Steers</dt>
							<dd>{data.actors.steers_24h}</dd>
							<dt>Last judged</dt>
							<dd>
								{#each data.actors.last_judged as j (j.judge)}
									<div>
										{j.judge} <span class="ssp-dim">{formatRelative(j.at)}</span>
									</div>
								{:else}
									<span class="ssp-none">Not judged</span>
								{/each}
							</dd>
						</dl>
					</section>
				</div>

				<div class="ssp-col">
					<section class="ssp-group">
						<h4 class="panel-subhd">Held in this context</h4>
						{#if blocks.length === 0}
							<p class="ssp-none">No blocks recorded in this context</p>
						{:else}
							<DataTable.DataTable label="Blocks in this context" columns={COLUMNS}>
								<tbody>
									{#each blocks as b (b.source + ':' + b.carrier)}
										<DataTable.DataTableRow>
											<DataTable.DataTableCell mono>{b.source}</DataTable.DataTableCell>
											<DataTable.DataTableCell>
												{#if b.carrier === 'missed'}
													<StatusMark tone="warning" icon={TriangleAlert} label="missed" />
												{:else}
													{CARRIED[b.carrier] ?? b.carrier}
												{/if}
											</DataTable.DataTableCell>
											<DataTable.DataTableCell align="end" mono>
												{formatCount(b.blocks)}
											</DataTable.DataTableCell>
											<DataTable.DataTableCell align="end" mono>
												<span class={b.repeats > 0 ? 'ssp-warn' : 'ssp-none'}>{b.repeats}</span>
											</DataTable.DataTableCell>
										</DataTable.DataTableRow>
									{/each}
								</tbody>
							</DataTable.DataTable>
						{/if}

						<h4 class="panel-subhd ssp-sub">Lessons held</h4>
						{#if data.holds.lessons.length === 0}
							<p class="ssp-none">No lessons held</p>
						{:else}
							<ul class="ssp-lessons">
								{#each data.holds.lessons as l (l.lesson_id)}
									<li>
										<a
											class="ssp-link ssp-mono"
											href={resolveAppPath(`/sessions/improvement/lessons/${l.lesson_id}`)}
										>
											#{l.lesson_id}
										</a>
										<span class="ssp-mono">{l.topic ?? '—'}</span>
										<span class="ssp-dim">
											rev {l.revision ?? '—'} · {l.route} · {formatClockAbsolute(l.held_at)}
										</span>
									</li>
								{/each}
							</ul>
						{/if}
						<p class="ssp-note">
							{data.holds.lessons_decided_in_context} lesson decisions made in this context
						</p>

						<dl class="ssp-facts">
							<dt>Client stages</dt>
							<dd class="ssp-mono">
								{#if data.holds.client_stages.length}{data.holds.client_stages.join(
										', '
									)}{:else}<span class="ssp-none">None</span>{/if}
							</dd>
							<dt>Memos</dt>
							<dd class="ssp-memos">
								{#each data.holds.memos as m (m.name)}
									<span class="ssp-mono">{m.name} ×{m.count}</span>
								{:else}
									<span class="ssp-none">None</span>
								{/each}
							</dd>
						</dl>
					</section>
				</div>
			</div>
			<div class="ssp-foot">
				<Button variant="ghost" size="sm" onclick={reload} disabled={loading}>
					<RefreshCw size={12} aria-hidden="true" />
					Reload
				</Button>
			</div>
		{/if}
	</div>
</SectionCard>

<style>
	.ssp-meta {
		font-family: var(--font-mono, monospace);
		font-size: var(--text-caption, 11px);
		color: var(--text-3);
		white-space: nowrap;
	}
	.ssp-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.ssp-grid {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(26rem, 1fr));
		gap: var(--space-4) var(--space-6);
	}
	.ssp-col {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		min-width: 0;
	}
	.ssp-group {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
	}
	.ssp-group h4 {
		margin: 0;
	}
	.ssp-sub {
		margin-top: var(--space-2);
	}
	.ssp-facts {
		display: grid;
		grid-template-columns: max-content 1fr;
		gap: var(--space-1) var(--space-3);
		margin: 0;
		font-size: var(--text-sm);
	}
	.ssp-facts dt {
		color: var(--text-2);
	}
	.ssp-facts dd {
		margin: 0;
		color: var(--text-1);
		overflow-wrap: anywhere;
		min-width: 0;
	}
	.ssp-mono {
		font-family: var(--font-mono, monospace);
	}
	.ssp-dim {
		font-size: var(--text-xs);
		color: var(--text-3);
		margin-left: var(--space-1);
	}
	.ssp-none {
		color: var(--text-3);
		margin: 0;
	}
	.ssp-warn {
		color: var(--status-warning-fg);
	}
	.ssp-line {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-1);
	}
	.ssp-contexts {
		margin: 0;
		padding: 0;
		list-style: none;
		font-family: var(--font-mono, monospace);
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	.ssp-contexts li {
		display: grid;
		grid-template-columns: 2ch max-content max-content;
		column-gap: var(--space-3);
	}
	.ssp-contexts .ssp-current {
		color: var(--text-strong);
	}
	.ssp-lessons {
		margin: 0;
		padding: 0;
		list-style: none;
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		font-size: var(--text-sm);
	}
	.ssp-lessons li {
		overflow-wrap: anywhere;
	}
	.ssp-note {
		margin: 0;
		font-size: var(--text-xs);
		color: var(--text-3);
	}
	.ssp-memos {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
	}
	.ssp-link {
		color: var(--interactive-active-fg);
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.ssp-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.ssp-foot {
		display: flex;
		justify-content: flex-end;
	}
	.ssp-skeleton {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.ssp-skel-row {
		height: 14px;
		border-radius: var(--r-tol);
		background: var(--surface-2);
	}
	.ssp-skel-row--short {
		width: 60%;
	}
</style>
