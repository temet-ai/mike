<!--
@component
Lessons mike placed as a rule or an agent statement, per project. mike never writes these into a
project on its own; here the user reads each lesson, sees the file it belongs in and the text it
would add, and accepts or declines it.
-->
<script lang="ts">
	import { SvelteMap, SvelteSet } from 'svelte/reactivity';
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
	import { decideProposal, getProposals } from '$lib/api/proposals';
	import type { DeclineReason, Proposal, ProposalDecision } from '$lib/api/proposals';
	import { KeptOrder } from '$lib/components/proposals/keptOrder';
	import { proposalOutcome, proposalTarget } from '$lib/components/proposals/proposalTarget';
	import { failureOf } from '$lib/decisions/loaded.svelte';
	import { sendOrFindOut } from '$lib/decisions/sendOrFindOut';
	import { projectNames } from '$lib/projectNames.svelte';
	import type { ProposalsPageData } from './+page';

	const { data }: { data: ProposalsPageData } = $props();

	const project = $derived(data.projects?.find((p) => p.project_uuid === data.selected) ?? null);

	const DECIDED: Record<'accept' | 'decline' | 'clear', ProposalDecision | null> = {
		accept: 'accepted',
		decline: 'declined',
		clear: null
	};

	const saving = new SvelteSet<number>();
	const refused = new SvelteMap<number, string>();
	/** Why each was declined on this visit; the API does not give the reason back. */
	const given = new SvelteMap<number, DeclineReason>();
	let announcement = $state('');

	const kept = new KeptOrder();
	const proposals = $derived(
		kept.apply(`${data.selected} ${data.order}`, data.proposals?.proposals ?? [])
	);

	function go(uuid: string, order: ListOrder): void {
		const sort = sortQuery(order);
		void goto(resolve(`/proposals?project=${encodeURIComponent(uuid)}${sort ? `&${sort}` : ''}`), {
			reset: false
		});
	}

	function choose(uuid: string): void {
		go(uuid, data.order);
	}

	interface Stored {
		decision: ProposalDecision | null;
	}

	/**
	 * How the proposal is decided now, or null when that has not changed. This reads beside the page:
	 * its own reload would replace the list with an error while mike does not answer.
	 */
	async function findChanged(
		before: Proposal,
		list: string,
		order: ListOrder
	): Promise<Stored | null> {
		const { proposals: now } = await getProposals(list, order);
		const found = now.find((p) => p.lesson_id === before.lesson_id);
		return found === undefined || found.decision === before.decision
			? null
			: { decision: found.decision };
	}

	async function decide(
		proposal: Proposal,
		answer: 'accept' | 'decline' | 'clear',
		reason?: DeclineReason
	): Promise<void> {
		const id = proposal.lesson_id;
		const { selected, order } = data;
		if (selected === null) return;
		saving.add(id);
		refused.delete(id);
		announcement = '';
		try {
			const { decision } = await sendOrFindOut<Stored>(
				async () => {
					await decideProposal(id, answer, reason);
					return { decision: DECIDED[answer] };
				},
				() => findChanged(proposal, selected, order)
			);
			const because = decision === DECIDED[answer] ? reason : undefined;
			if (because === undefined) given.delete(id);
			else given.set(id, because);
			await invalidateAll();
			const decided = { ...proposal, decision };
			const outcome = proposalOutcome(decided, proposalTarget(proposal), because ?? null);
			announcement = `Lesson ${id}: ${outcome ?? 'Waiting on you.'}`;
		} catch (e) {
			refused.set(id, failureOf(e).message);
		} finally {
			saving.delete(id);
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
	<p class="sr-only" role="status">{announcement}</p>
	<PageIntro
		title="Proposals"
		level="h1"
		description="Some lessons are short standing rules for certain files, or say how one of your agents should work. mike never writes those into your project: you accept or decline them here, and your answer is kept as feedback."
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
						{#each proposals as proposal (proposal.lesson_id)}
							<ProposalRow
								{proposal}
								showChance={data.order === 'suggested'}
								chance={chanceFor(data.proposals.suggested_accept, proposal.lesson_id)}
								busy={saving.has(proposal.lesson_id)}
								error={refused.get(proposal.lesson_id) ?? null}
								declinedFor={given.get(proposal.lesson_id) ?? null}
								onDecide={(answer, reason) => void decide(proposal, answer, reason)}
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
