<!--
@component
Lessons mike placed as a rule or an agent statement, per project. mike never writes these into a
project on its own; here the user reads each lesson, sees the file it belongs in and the text it
would add, and accepts or declines it.
-->
<script lang="ts">
	import { goto, invalidateAll } from '$app/navigation';
	import { resolve } from '$app/paths';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import EmptyStateOnboarding from '$lib/components/shared/EmptyStateOnboarding.svelte';
	import ProjectTabs from '$lib/components/shared/ProjectTabs.svelte';
	import ProposalRow from '$lib/components/proposals/ProposalRow.svelte';
	import ListOrderSelect from '$lib/components/shared/ListOrderSelect.svelte';
	import { chanceFor, sortQuery } from '$lib/suggestedOrder';
	import type { ListOrder } from '$lib/suggestedOrder';
	import { decideProposal } from '$lib/api/proposals';
	import { projectNames } from '$lib/projectNames.svelte';
	import type { ProposalsPageData } from './+page';

	const { data }: { data: ProposalsPageData } = $props();

	const project = $derived(data.projects?.find((p) => p.project_uuid === data.selected) ?? null);

	let busy = $state<number | null>(null);
	let failed = $state<{ id: number; message: string } | null>(null);

	function go(uuid: string, order: ListOrder): void {
		const sort = sortQuery(order);
		void goto(resolve(`/proposals?project=${encodeURIComponent(uuid)}${sort ? `&${sort}` : ''}`), {
			reset: false
		});
	}

	function choose(uuid: string): void {
		go(uuid, data.order);
	}

	async function decide(id: number, decision: 'accept' | 'decline' | 'clear'): Promise<void> {
		busy = id;
		failed = null;
		try {
			await decideProposal(id, decision);
			await invalidateAll();
		} catch (e) {
			failed = { id, message: e instanceof Error ? e.message : String(e) };
		} finally {
			busy = null;
		}
	}

	function projectNote(proposals: number, undecided: number): string {
		const total = `${proposals} ${proposals === 1 ? 'proposal' : 'proposals'}`;
		return undecided > 0 ? `${total}, ${undecided} waiting on you` : total;
	}
</script>

<svelte:head>
	<title>Proposals — mike</title>
</svelte:head>

<section class="pp" aria-label="Proposals">
	<PageIntro
		title="Proposals"
		level="h1"
		description="Some lessons are short standing rules for certain files, or say how one of your agents should work. mike never writes those into your project; it lists them here for you to accept or decline."
	/>

	{#if data.projectsError}
		<LoadErrorBanner
			title="Could not load the projects"
			detail={data.projectsError}
			onRetry={() => void invalidateAll()}
		/>
	{:else if !data.projects || data.projects.length === 0}
		<EmptyStateOnboarding
			headline="No proposals yet"
			body="A proposal appears when mike decides a lesson belongs in a rule or an agent definition rather than in a skill or memory."
			command={null}
			confirmation="Nothing is added to your project until you accept it."
		/>
	{:else}
		<ProjectTabs
			projects={data.projects.map((p) => ({
				uuid: p.project_uuid,
				path: p.project_path,
				note: projectNote(p.proposals, p.undecided)
			}))}
			selected={data.selected}
			onSelect={choose}
		>
			{#if project}
				<PageIntro
					title={projectNames.name(project.project_path)}
					level="h2"
					description={projectNames.place(project.project_path) ?? undefined}
				/>
				{#if data.proposalsError}
					<LoadErrorBanner
						title="Could not load this project's proposals"
						detail={data.proposalsError}
						onRetry={() => void invalidateAll()}
					/>
				{:else if data.proposals}
					<ListOrderSelect
						order={data.order}
						onChange={(order) => go(project.project_uuid, order)}
					/>
					<div class="pp-rows">
						{#each data.proposals.proposals as proposal (proposal.lesson_id)}
							<ProposalRow
								{proposal}
								showChance={data.order === 'suggested'}
								chance={chanceFor(data.proposals.suggested_accept, proposal.lesson_id)}
								busy={busy === proposal.lesson_id}
								error={failed?.id === proposal.lesson_id ? failed.message : null}
								onDecide={(d) => void decide(proposal.lesson_id, d)}
							/>
						{/each}
					</div>
				{/if}
			{/if}
		</ProjectTabs>
	{/if}
</section>

<style>
	.pp {
		display: flex;
		flex-direction: column;
		gap: var(--space-5);
		max-width: 1600px;
		padding: var(--space-5) var(--space-6) var(--space-8);
	}
	.pp-rows {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
</style>
