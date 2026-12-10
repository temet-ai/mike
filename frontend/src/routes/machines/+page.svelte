<script lang="ts">
	import { onMount } from 'svelte';
	import { RefreshCw, Server } from '@lucide/svelte';
	import { ApiError } from '$lib/api';
	import { listMachines, type MachineNow } from '$lib/api/state';
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import FilteredEmptyState from '$lib/components/shared/FilteredEmptyState.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import MachinesTable from '$lib/components/machines/MachinesTable.svelte';
	import { Button } from '$lib/components/ui/button';

	const POLL_MS = 30_000;
	const TICK_MS = 10_000;

	let machines = $state<MachineNow[]>([]);
	let loaded = $state(false);
	let loading = $state(false);
	let error = $state<string | null>(null);
	let now = $state(Date.now());

	function message(err: unknown): string {
		return err instanceof ApiError ? err.message : String(err);
	}

	/** Reload replaces the list; a poll repaints the machines already shown and adds none. */
	async function refresh(replace: boolean): Promise<void> {
		loading = true;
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

	onMount(() => {
		void refresh(true);
		const poll = setInterval(() => {
			if (document.visibilityState === 'visible') void refresh(false);
		}, POLL_MS);
		const tick = setInterval(() => (now = Date.now()), TICK_MS);
		return () => {
			clearInterval(poll);
			clearInterval(tick);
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
