<!--
@component
Wright: what is wrong in mike now and what was wrong before, what Wright did about each, what a
fix changed, with the conversation on top and the queues below it. Design: artifacts/2026-10-16/resident/PAGE_SPEC.md;
API: artifacts/2026-11-14/wright/BUILD_PLAN.md.
-->
<script lang="ts">
	import { resolvedPathWithSearch } from '$lib/resolveHref';
	import { onMount, tick, untrack } from 'svelte';
	import { replaceState } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { Button } from '$lib/components/ui/button';
	import { Select } from '$lib/components/ui/select';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import WrightActionRow from '$lib/components/wright/WrightActionRow.svelte';
	import WrightBand from '$lib/components/wright/WrightBand.svelte';
	import WrightTriage, { type TriageView } from '$lib/components/wright/WrightTriage.svelte';
	import WrightConversation from '$lib/components/wright/WrightConversation.svelte';
	import WrightNote from '$lib/components/wright/WrightNote.svelte';
	import WrightFixRow from '$lib/components/wright/WrightFixRow.svelte';
	import WrightFollowupRow from '$lib/components/wright/WrightFollowupRow.svelte';
	import WrightProblemDetail from '$lib/components/wright/WrightProblemDetail.svelte';
	import WrightProblemRow from '$lib/components/wright/WrightProblemRow.svelte';
	import {
		getProblem,
		listCauseProblems,
		type WrightCause,
		type WrightProblem
	} from '$lib/api/wright';
	import { errorMessage, type Feed } from '$lib/wright/feed';
	import {
		hashWithoutPair,
		pairTokenFromHash,
		readOperatorToken,
		storeOperatorToken
	} from '$lib/wright/pairing';
	import { causeBadge, causeState, commonCauseState } from '$lib/wright/causes';
	import {
		FOLLOWUP_FILTERS,
		commonState,
		dayAndTime,
		followupBadge,
		groupByDay,
		groupProblemsByKind
	} from '$lib/wright/present';
	import { createWrightStore } from '$lib/wright/store.svelte';
	import { proxyEvents } from '$lib/ws.svelte';

	const store = createWrightStore();

	const TRIAGE_VIEW_KEY = 'mike:wright:triage-view';
	/** Ranked or By area: remembered in this browser only. */
	let triageView = $state<TriageView>('ranked');

	function readTriageView(): void {
		try {
			const saved = localStorage.getItem(TRIAGE_VIEW_KEY);
			if (saved === 'ranked' || saved === 'area') triageView = saved;
		} catch {
			// Storage blocked: the queue opens on Ranked.
		}
	}

	function rememberTriageView(view: TriageView): void {
		triageView = view;
		try {
			localStorage.setItem(TRIAGE_VIEW_KEY, view);
		} catch {
			// The choice lasts until the page is closed.
		}
	}

	let token = $state<string | null>(null);
	const paired = $derived(token !== null);

	const problems = $derived<WrightProblem[]>([...store.open.rows, ...store.earlier.rows]);
	const problemById = (id: number): WrightProblem | undefined => problems.find((p) => p.id === id);

	/** A row a link can ask for, by the id it has on the page: `#cause-18`, `#problem-703`. */
	type Item = { kind: 'cause' | 'problem'; id: number };

	type ProblemBand = 'open' | 'earlier';
	const bandOf = (problem: WrightProblem): ProblemBand =>
		problem.state === 'open' ? 'open' : 'earlier';

	/** The item on show because a link asked for it. */
	let requested = $state.raw<Item | null>(null);
	/** The problem a link asked for, when the lists do not reach it: older than the rows loaded. */
	let linked = $state.raw<WrightProblem | null>(null);
	let linkError = $state.raw<{ item: Item; detail: string } | null>(null);
	const requestedCause = $derived(requested?.kind === 'cause' ? requested.id : null);
	const requestedProblem = $derived(requested?.kind === 'problem' ? requested.id : null);
	/** The band that holds the requested row. */
	const requestedBand = $derived.by<'triage' | ProblemBand | null>(() => {
		if (requested === null) return null;
		if (requested.kind === 'cause') return 'triage';
		const { id } = requested;
		if (store.open.rows.some((p) => p.id === id)) return 'open';
		if (store.earlier.rows.some((p) => p.id === id)) return 'earlier';
		return linked === null ? null : bandOf(linked);
	});

	/** The band's rows, and after them the problem a link asked for when it is not among them. */
	function rowsWithLinked(rows: WrightProblem[], band: ProblemBand): WrightProblem[] {
		if (linked === null || bandOf(linked) !== band || problemById(linked.id)) return rows;
		return [...rows, linked];
	}

	/** The open problems of each cause that has several: a problem's own row does not name its cause. */
	let causeMembers = $state.raw<Record<number, number[]>>({});
	/** The counts each cause had when its members were read: a member that joins or leaves changes them. */
	const membersRead: Record<number, string> = {};
	const memberCounts = (cause: WrightCause): string => `${cause.problems}/${cause.observations}`;

	/** The queued cause of a problem: the one it leads, or the one it is a member of. */
	function causeOf(problemId: number): WrightCause | undefined {
		const queue = store.causes.rows;
		return (
			queue.find((c) => c.problem_id === problemId) ??
			queue.find((c) => causeMembers[c.cause_id]?.includes(problemId))
		);
	}

	/** Where a problem's cause is on the page: its cause in the queue, else its own row. */
	function causeRowId(problemId: number): string {
		const cause = causeOf(problemId);
		return cause === undefined ? `problem-${problemId}` : `cause-${cause.cause_id}`;
	}

	/** A cause lists its open problems only, so there is no use reading the lists for a healed one. */
	function mayBeOpen(problemId: number): boolean {
		const { rows, held, cursor } = store.open;
		if (rows.some((p) => p.id === problemId) || held.some((p) => p.id === problemId)) return true;
		return cursor !== null && !store.earlier.rows.some((p) => p.id === problemId);
	}

	async function readMembers(cause: WrightCause): Promise<void> {
		membersRead[cause.cause_id] = memberCounts(cause);
		try {
			const members = await listCauseProblems(cause.cause_id);
			causeMembers = { ...causeMembers, [cause.cause_id]: members.map((p) => p.id) };
		} catch {
			// The title opens the problem's own row until the next refresh reads the members.
			delete membersRead[cause.cause_id];
		}
	}

	$effect(() => {
		if (store.causes.status !== 'ready' || store.open.status !== 'ready') return;
		const unplaced = store.messages.rows
			.flatMap((message) => message.links)
			.some((link) => link.kind === 'problem' && !causeOf(link.id) && mayBeOpen(link.id));
		if (!unplaced) return;
		for (const cause of store.causes.rows) {
			if (cause.problems > 1 && membersRead[cause.cause_id] !== memberCounts(cause)) {
				void readMembers(cause);
			}
		}
	});

	const waitingCauses = $derived(
		store.causes.rows.filter((c) => causeState(c, store.waitedHours) === 'waiting').length
	);
	/** The queue's usual state is named here once; only the rows that differ carry a badge. */
	const commonCause = $derived(commonCauseState(store.causes.rows, store.waitedHours));
	const causeMeta = $derived(
		`${waitingCauses > 0 ? `${waitingCauses} waiting · ` : commonCause !== null ? `${store.causes.rows.filter((c) => causeState(c, store.waitedHours) === commonCause).length} ${causeBadge(commonCause).label.toLowerCase()} · ` : ''}${store.causes.rows.length} ${store.causes.rows.length === 1 ? 'cause' : 'causes'}`
	);
	/** When the open problems were last seen, if most share it: the section's count says it once. */
	const commonSeen = $derived(commonState(store.open.rows.map((p) => dayAndTime(p.last_seen_at))));
	const openMeta = $derived(
		`${store.open.total ?? store.open.rows.length} open${commonSeen !== null ? ` · checked ${commonSeen.replace(/^Today /, '')}` : ''}`
	);
	const commonFollowup = $derived(commonState(store.followups.rows.map((f) => f.state)));
	const stuckFollowups = $derived(store.followups.rows.filter((f) => f.state === 'stuck').length);
	const followupMeta = $derived.by(() => {
		const rows = store.followups.rows;
		const parts: string[] = [];
		if (stuckFollowups > 0 && commonFollowup !== 'stuck') parts.push(`${stuckFollowups} stuck`);
		if (commonFollowup !== null) {
			const n = rows.filter((f) => f.state === commonFollowup).length;
			parts.push(`${n} ${followupBadge(commonFollowup).label.toLowerCase()}`);
		}
		parts.push(`${rows.length} listed`);
		return parts.join(' · ');
	});
	const actionDays = $derived(groupByDay(store.actions.rows, (a) => a.created_at));

	function itemFromHash(hash: string): Item | null {
		const match = /^#(cause|problem)-(\d+)$/.exec(hash);
		return match === null ? null : { kind: match[1] as Item['kind'], id: Number(match[2]) };
	}

	/** Settles when the lists have loaded: which band holds a problem is known only then. */
	let loaded: Promise<void> = Promise.resolve();
	/** The item asked for last, so an answer that comes after a newer request is dropped. */
	let asked: Item | null = null;

	/** Opens the band and the row of what a link names, and brings the row to the top. */
	async function openItem(item: Item): Promise<void> {
		asked = item;
		requested = null;
		linkError = null;
		await loaded;
		if (item.kind === 'problem' && !problemById(item.id) && linked?.id !== item.id) {
			try {
				const { problem } = await getProblem(item.id, { episode_limit: 1 });
				if (asked === item) linked = problem;
			} catch (err) {
				if (asked !== item) return;
				linkError = { item, detail: errorMessage(err) };
				await tick();
				document.querySelector('.wr-link-error')?.scrollIntoView({ block: 'nearest' });
				return;
			}
		}
		await tick();
		if (asked !== item) return;
		requested = item;
		await tick();
		// After the browser's own jump to the fragment, which can land on another row of the problem.
		setTimeout(() => {
			const row = document.querySelector<HTMLElement>(
				`#wright-band-${requestedBand} [id="${item.kind}-${item.id}"]`
			);
			row?.scrollIntoView({ block: 'start' });
			row?.querySelector<HTMLElement>('button[aria-expanded]')?.focus({ preventScroll: true });
		});
	}

	function readHash(): void {
		const item = itemFromHash(window.location.hash);
		if (item === null) {
			asked = null;
			requested = null;
		} else if (item.kind !== asked?.kind || item.id !== asked.id) {
			void openItem(item);
		}
	}

	/** A click on a row's link opens the row even when the address already names it. */
	function onLinkClick(event: MouseEvent): void {
		if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey)
			return;
		const link = event.target instanceof Element ? event.target.closest('a') : null;
		const item = itemFromHash(link?.getAttribute('href') ?? '');
		if (item !== null) void openItem(item);
	}

	function takePairing(): void {
		const pairToken = pairTokenFromHash(window.location.hash);
		if (pairToken !== null) {
			storeOperatorToken(pairToken);
			const { pathname, search, hash } = window.location;
			const clean = resolvedPathWithSearch(pathname, `${search}${hashWithoutPair(hash)}`);
			try {
				replaceState(clean, {});
			} catch {
				history.replaceState(history.state, '', clean);
			}
		}
		token = readOperatorToken();
	}

	onMount(() => {
		takePairing();
		readTriageView();
		loaded = store.loadAll();
		readHash();
		const stop = store.startLive();
		const onVisible = (): void => {
			if (document.visibilityState === 'visible') void store.refresh();
		};
		document.addEventListener('visibilitychange', onVisible);
		window.addEventListener('hashchange', readHash);
		document.addEventListener('click', onLinkClick);
		return () => {
			stop();
			document.removeEventListener('visibilitychange', onVisible);
			window.removeEventListener('hashchange', readHash);
			document.removeEventListener('click', onLinkClick);
		};
	});

	// A reconnect reloads the real state: what arrived while the socket was down is not lost.
	let hadConnection = false;
	let dropped = false;
	$effect(() => {
		const state = proxyEvents.state;
		if (state === 'connected') {
			if (dropped) untrack(() => void store.loadAll());
			hadConnection = true;
			dropped = false;
		} else if (hadConnection) {
			dropped = true;
		}
	});
</script>

{#snippet problemList(
	feed: Feed<WrightProblem>,
	empty: string,
	onMore: () => void,
	unmarked: 'open' | 'healthy',
	seen: string | null = null,
	grouped: boolean = false
)}
	{@const rows = rowsWithLinked(feed.rows, unmarked === 'open' ? 'open' : 'earlier')}
	{#if feed.status === 'loading'}
		<WrightNote>Loading.</WrightNote>
	{:else if feed.status === 'error'}
		<LoadErrorBanner
			title="Could not load problems"
			detail={feed.error ?? ''}
			onRetry={() => void store.loadAll()}
		/>
	{:else if feed.status === 'missing'}
		<WrightNote>Not in the running mike yet.</WrightNote>
	{:else if rows.length === 0}
		<WrightNote>{empty}</WrightNote>
	{:else}
		{#each grouped ? groupProblemsByKind(rows) : [null] as group (group?.check ?? '')}
			{#if group !== null}
				<p class="machine wr-subday">
					<span>{group.title}</span> · {group.rows.length}{group.shared.length > 0
						? ` · ${group.shared.join(' · ')}`
						: ''}{group.lastSeen !== null && group.lastSeen !== seen
						? ` · last seen ${group.lastSeen.replace(/^(Today|Yesterday)/, (w) => w.toLowerCase())}`
						: ''}
				</p>
			{/if}
			<ul class="wr-rows" role="list" aria-label={group?.title}>
				{#each group?.rows ?? rows as problem (problem.id)}
					<WrightProblemRow
						{problem}
						unmarkedState={unmarked}
						commonLastSeen={group?.lastSeen ?? seen}
						grouped={group !== null}
						sharedFigures={group?.shared ?? []}
						requestOpen={requestedProblem === problem.id}
						onOpen={(id) => void store.loadDetail(id)}
					>
						<WrightProblemDetail
							{problem}
							detail={store.details[problem.id]}
							undo={store.undo}
							onUndo={(id) => void store.undoAction(id)}
							onMore={(which) => void store.moreDetail(problem.id, which)}
							onRetry={() => void store.loadDetail(problem.id)}
						/>
					</WrightProblemRow>
				{/each}
			</ul>
		{/each}
		{#if feed.cursor !== null}
			<Button variant="outline" size="sm" disabled={feed.loadingMore} onclick={onMore}>
				Load more
			</Button>
		{/if}
	{/if}
{/snippet}

{#snippet problemDetail(problem: WrightProblem)}
	<WrightProblemDetail
		{problem}
		detail={store.details[problem.id]}
		undo={store.undo}
		onUndo={(id) => void store.undoAction(id)}
		onMore={(which) => void store.moreDetail(problem.id, which)}
		onRetry={() => void store.loadDetail(problem.id)}
	/>
{/snippet}

{#snippet causeList()}
	<WrightTriage
		causes={store.causes.rows}
		status={store.causes.status}
		error={store.causes.error}
		waitedHours={store.waitedHours}
		groups={store.groups}
		maxAttempts={store.maxAttempts}
		causeProblems={store.causeProblems}
		evidenceOf={(id) =>
			(
				store.open.rows.find((p) => p.id === id) ??
				store.earlier.rows.find((p) => p.id === id) ??
				store.fetchedProblems[id]
			)?.latest_evidence}
		{paired}
		busy={store.triageBusy}
		actionError={store.triageError}
		initialView={triageView}
		onView={rememberTriageView}
		{requestedCause}
		onClearError={store.clearTriageError}
		onRetry={() => void store.loadAll()}
		onPin={(id, pinned) => store.pinCause(id, pinned)}
		onMove={(id, priority) => store.moveCause(id, priority)}
		onMerge={(rootId, ids) => store.mergeCauses(rootId, ids)}
		onSeparate={(mergeId) => store.separateMerge(mergeId)}
		onGroup={(ids, target) => store.groupCauses(ids, target)}
		onOpenCause={(cause) => void store.loadCauseProblems(cause.cause_id)}
		onRetryProblems={(id) => void store.loadCauseProblems(id)}
		onShowHeldProblems={(id) => store.showHeldCauseProblems(id)}
		onOpenProblem={(id) => void store.loadDetail(id)}
		problem={problemDetail}
	/>
{/snippet}

{#snippet followupList()}
	{#if store.followups.status === 'loading'}
		<WrightNote>Loading.</WrightNote>
	{:else if store.followups.status === 'missing'}
		<WrightNote>Not in the running mike yet.</WrightNote>
	{:else if store.followups.status === 'error'}
		<LoadErrorBanner
			title="Could not load follow-ups"
			detail={store.followups.error ?? ''}
			onRetry={() => void store.setFollowupFilter(store.followupFilter)}
		/>
	{:else if store.followups.rows.length === 0}
		<WrightNote>
			{store.followupFilter === 'all'
				? 'Nothing filed yet. Wright adds a follow-up each time its engineer finds something to change.'
				: 'No follow-ups in that state.'}
		</WrightNote>
	{:else}
		<ul class="wr-rows" role="list">
			{#each store.followups.rows as followup (followup.id)}
				<WrightFollowupRow
					{followup}
					limits={store.followupLimits}
					unmarkedState={commonFollowup}
				/>
			{/each}
		</ul>
		{#if store.followups.cursor !== null}
			<Button
				variant="outline"
				size="sm"
				disabled={store.followups.loadingMore}
				onclick={() => void store.moreFollowups()}
			>
				Load more
			</Button>
		{/if}
	{/if}
{/snippet}

<div class="wr-scroll">
	<section class="wr" aria-label="Wright">
		<PageIntro
			title="Wright"
			level="h1"
			description="Wright finds what goes wrong in sessions, mail and fleets, fixes it, and tells you what it did. Ask it about anything here, or tell it what to leave alone."
		/>
		{#if store.watchEnabled === false}
			<WrightNote role="status">
				Wright is off. Turn it on in <a href={resolve('/settings')}>settings</a>.
			</WrightNote>
		{/if}

		<div class="wr-body">
			<section class="wr-convo" aria-labelledby="wr-convo-h">
				<h2 class="machine wr-col-h" id="wr-convo-h">Conversation</h2>
				<WrightConversation
					messages={store.messages.rows}
					status={store.messages.status}
					error={store.messages.error}
					pendingReply={store.pendingReply}
					{paired}
					sending={store.sending}
					sendError={store.sendError}
					undo={store.undo}
					{causeRowId}
					onSend={(text) => store.send(text)}
					onUndoSteer={(message) => void store.undoSteer(message)}
					onRetry={() => void store.loadAll()}
				/>
			</section>

			<section class="wr-doing" aria-labelledby="wr-doing-h">
				<h2 class="machine wr-col-h" id="wr-doing-h">What Wright is doing</h2>
				{#if linkError !== null}
					{@const { item, detail } = linkError}
					<div class="wr-link-error">
						<LoadErrorBanner
							title={`Could not open problem ${item.id}`}
							{detail}
							onRetry={() => void openItem(item)}
						/>
					</div>
				{/if}
				<div class="edge mech-group wr-stack">
					<WrightBand
						id="triage"
						label="Triage queue"
						meta={causeMeta}
						held={store.causes.held.length}
						onShowHeld={store.showHeldCauses}
						requestOpen={requestedBand === 'triage'}
					>
						{@render causeList()}
					</WrightBand>

					<WrightBand
						id="open"
						label="Open now"
						meta={openMeta}
						held={store.open.held.length}
						onShowHeld={store.showHeldOpen}
						requestOpen={requestedBand === 'open'}
					>
						{@render problemList(
							store.open,
							'Nothing open. Wright checks every hour, and straight away when something fails.',
							() => void store.moreOpen(),
							'open',
							commonSeen,
							true
						)}
					</WrightBand>

					<WrightBand
						id="followups"
						label="Follow-ups"
						meta={followupMeta}
						held={store.followups.held.length}
						onShowHeld={store.showHeldFollowups}
					>
						<div class="wr-filter">
							<Select
								label="Show"
								value={store.followupFilter}
								options={FOLLOWUP_FILTERS}
								onchange={(event) =>
									void store.setFollowupFilter(
										event.currentTarget.value as typeof store.followupFilter
									)}
							/>
						</div>
						{@render followupList()}
					</WrightBand>

					<WrightBand
						id="earlier"
						label="Healthy again"
						meta={`${store.earlier.total ?? store.earlier.rows.length} ${(store.earlier.total ?? store.earlier.rows.length) === 1 ? 'problem' : 'problems'}`}
						held={store.earlier.held.length}
						onShowHeld={store.showHeldEarlier}
						requestOpen={requestedBand === 'earlier'}
						defaultOpen={false}
					>
						{@render problemList(
							store.earlier,
							'Nothing has healed yet.',
							() => void store.moreEarlier(),
							'healthy'
						)}
					</WrightBand>

					<WrightBand
						id="did"
						label="What it did"
						meta="{store.actions.rows.length} listed"
						held={store.actions.held.length}
						onShowHeld={store.showHeldActions}
					>
						{#if store.actions.status === 'loading'}
							<WrightNote>Loading.</WrightNote>
						{:else if store.actions.status === 'missing'}
							<WrightNote>
								Not in the running mike yet. Wright's known fixes appear here once they are
								deployed.
							</WrightNote>
						{:else if store.actions.status === 'error'}
							<LoadErrorBanner
								title="Could not load what Wright did"
								detail={store.actions.error ?? ''}
								onRetry={() => void store.loadAll()}
							/>
						{:else if store.actions.rows.length === 0}
							<WrightNote>Nothing done yet.</WrightNote>
						{:else}
							{#each actionDays as group (group.day)}
								<p class="machine wr-subday">{group.day}</p>
								<ul class="wr-rows" role="list">
									{#each group.rows as action (action.id)}
										<WrightActionRow
											{action}
											problem={problemById(action.problem_id)}
											undo={store.undo[`action-${action.id}`]}
											onUndo={(id) => void store.undoAction(id)}
										/>
									{/each}
								</ul>
							{/each}
							{#if store.actions.cursor !== null}
								<Button
									variant="outline"
									size="sm"
									disabled={store.actions.loadingMore}
									onclick={() => void store.moreActions()}
								>
									Load earlier
								</Button>
							{/if}
						{/if}
					</WrightBand>

					<WrightBand
						id="fixes"
						label="Known fixes"
						meta={`${store.remedies.rows.length} ${store.remedies.rows.length === 1 ? 'fix' : 'fixes'}`}
						defaultOpen={false}
					>
						{#if store.remedies.status === 'loading'}
							<WrightNote>Loading.</WrightNote>
						{:else if store.remedies.status === 'missing'}
							<WrightNote>Not in the running mike yet.</WrightNote>
						{:else if store.remedies.status === 'error'}
							<LoadErrorBanner
								title="Could not load known fixes"
								detail={store.remedies.error ?? ''}
								onRetry={() => void store.loadAll()}
							/>
						{:else if store.remedies.rows.length === 0}
							<WrightNote>
								None yet. Wright adds one each time it solves a problem that will come back.
							</WrightNote>
						{:else}
							<ul class="wr-rows" role="list">
								{#each store.remedies.rows as remedy (remedy.name)}
									<WrightFixRow {remedy} actions={store.actions.rows} />
								{/each}
							</ul>
						{/if}
					</WrightBand>
				</div>
			</section>
		</div>
	</section>
</div>

<style>
	.wr-scroll {
		min-height: 0;
		background: var(--surface-bg);
		container-type: inline-size;
	}

	.wr {
		display: flex;
		flex-direction: column;
		gap: var(--space-5);
		max-width: 1600px;
		padding: var(--space-5) var(--space-6) var(--space-8);
	}

	/* The conversation on top, everything Wright is doing below it, each the full page width. */
	.wr-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-6);
	}

	.wr-convo {
		min-width: 0;
	}

	.wr-doing {
		min-width: 0;
		display: flex;
		flex-direction: column;
	}

	.wr-col-h {
		margin: 0 0 var(--space-2);
		color: var(--text-3);
	}

	.wr-link-error {
		margin-block-end: var(--space-3);
		scroll-margin-block: var(--space-6);
	}

	.wr-stack {
		--edge-line: var(--border-subtle);
		--edge-surface: var(--surface-card);
	}

	.wr-rows {
		margin: 0;
		padding: 0;
		list-style: none;
	}

	.wr-filter {
		inline-size: 14rem;
	}

	/* A group heading is never larger than the section label above it. */
	.wr-subday {
		margin: var(--space-2) 0 0;
		font-size: var(--text-xs);
		font-weight: 400;
		color: var(--text-3);
	}

	@container (max-width: 860px) {
		.wr {
			padding: var(--space-4) var(--space-4) var(--space-6);
		}
	}
</style>
