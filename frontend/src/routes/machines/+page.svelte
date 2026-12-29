<script lang="ts">
	import { onMount } from 'svelte';
	import { RefreshCw, Server, TriangleAlert } from '@lucide/svelte';
	import { ApiError } from '$lib/api';
	import { getMikeState, listMachines, type MachineNow } from '$lib/api/state';
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import FilteredEmptyState from '$lib/components/shared/FilteredEmptyState.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import KeepsFailingTable from '$lib/components/machines/KeepsFailingTable.svelte';
	import MachinesTable from '$lib/components/machines/MachinesTable.svelte';
	import { failureRows, repaintRows, type FailureRow } from '$lib/components/machines/failing';
	import { Button } from '$lib/components/ui/button';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import { formatClockAbsolute } from '$lib/time';

	const POLL_MS = 30_000;
	const TICK_MS = 10_000;

	let machines = $state<MachineNow[]>([]);
	let loaded = $state(false);
	let loading = $state(false);
	let error = $state<string | null>(null);
	let now = $state(Date.now());
	let failing = $state.raw<FailureRow[]>([]);
	let failingKnown = $state(true);
	let failingError = $state('');
	/** Failures a poll found that the table does not show yet. */
	let failingWaiting = $state(0);
	let failingReadAt = $state<string | null>(null);

	function message(err: unknown): string {
		return err instanceof ApiError ? err.message : String(err);
	}

	/** Reload replaces the list; a poll repaints the machines already shown and adds none. */
	async function refresh(replace: boolean): Promise<void> {
		loading = true;
		void refreshFailing(replace);
		try {
			const next = await listMachines();
			if (replace || !loaded) {
				machines = next;
			} else {
				const fresh = new Map(next.map((m) => [m.machine_uuid, m]));
				machines = machines.map((m) => fresh.get(m.machine_uuid) ?? m);
			}
			loaded = true;
			error = null;
			now = Date.now();
		} catch (err) {
			error = message(err);
		} finally {
			loading = false;
		}
	}

	/** The rows stay when it is not known what fails now; the card then says when it last was. */
	async function refreshFailing(replace: boolean): Promise<void> {
		let why = 'mike could not read it from the database.';
		const next = await getMikeState().catch((err: unknown) => {
			why = message(err);
			return null;
		});
		failingError = why;
		failingKnown = next?.failing != null;
		if (next?.failing_read_at) failingReadAt = next.failing_read_at;
		if (!next?.failing) return;
		// With no row on the page there is none to move.
		if (replace || failing.length === 0) {
			failing = failureRows(next.failing);
			failingWaiting = 0;
		} else {
			({ rows: failing, waiting: failingWaiting } = repaintRows(failing, next.failing));
		}
	}

	onMount(() => {
		void refresh(true);
		// A followed notice can name a failure that began after the last read.
		const onHash = () => void refreshFailing(true);
		window.addEventListener('hashchange', onHash);
		const poll = setInterval(() => {
			if (document.visibilityState === 'visible') void refresh(false);
		}, POLL_MS);
		const tick = setInterval(() => (now = Date.now()), TICK_MS);
		return () => {
			clearInterval(poll);
			clearInterval(tick);
			window.removeEventListener('hashchange', onHash);
		};
	});
</script>

<svelte:head><title>Machines — mike</title></svelte:head>

<section class="flex flex-col gap-6 overflow-y-auto p-6" data-slot="machines-page">
	<PageIntro
		title="Machines"
		description="Every machine that runs mike, from the heartbeat each one writes every minute."
		learnMoreHref="/help/docs/state-and-machines"
	>
		{#snippet actions()}
			<Button variant="ghost" size="sm" onclick={() => void refresh(true)} disabled={loading}>
				<RefreshCw size={12} aria-hidden="true" />
				Reload
			</Button>
		{/snippet}
	</PageIntro>

	{#if error}
		<LoadErrorBanner
			title="Couldn't load machines"
			detail={error}
			hint="The inspect API on :9989 may be down."
			onRetry={() => void refresh(false)}
		/>
	{/if}

	{#if !loaded && !error}
		<SectionCard title="Machines" ariaLabel="Machines">
			<div class="mp-skeleton" aria-hidden="true">
				{#each [0, 1, 2, 3, 4] as i (i)}
					<div class="mp-skel-row"></div>
				{/each}
			</div>
		</SectionCard>
	{:else if loaded}
		<SectionCard title="Machines" ariaLabel="Machines">
			{#if machines.length === 0}
				<FilteredEmptyState
					icon={Server}
					filtered={false}
					emptyText="No machines have registered"
					emptySubtext="A machine is listed after mike starts on it."
					filteredText=""
				/>
			{:else}
				<MachinesTable {machines} {now} />
			{/if}
		</SectionCard>
	{/if}

	{#if loaded && failing.length > 0}
		<SectionCard
			title="Keeps failing"
			ariaLabel="Keeps failing"
			titleTooltip="Jobs and workers that failed the same way at least three times in a row, over an hour or more."
		>
			{#snippet headerActions()}
				{#if !failingKnown && failingReadAt}
					<StatusMark
						tone="warning"
						icon={TriangleAlert}
						label={`not known since ${formatClockAbsolute(failingReadAt)}`}
					/>
				{:else if failingWaiting > 0}
					<Button variant="ghost" size="sm" class="-my-2" onclick={() => void refreshFailing(true)}>
						Show {failingWaiting}
						{failingWaiting === 1 ? 'change' : 'changes'}
					</Button>
				{/if}
			{/snippet}
			<KeepsFailingTable rows={failing} />
		</SectionCard>
	{:else if loaded && !failingKnown}
		<LoadErrorBanner
			title="Couldn't load what keeps failing"
			detail={failingError}
			onRetry={() => void refreshFailing(true)}
		/>
	{/if}
</section>

<style>
	.mp-skeleton {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.mp-skel-row {
		height: 14px;
		border-radius: var(--r-tol);
		background: var(--surface-2);
	}
</style>
