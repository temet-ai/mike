<!--
@component
Sessions › What the judge did: a summary strip, what is waiting on you as tabs with counts
(`?waiting=` in the URL), and beside it a sticky rail answering whether corrections are falling.
The page is there at once; each part keeps its room and fills in when its own request answers, and
a part that fails says so in its own place.
See artifacts/2026-09-29/judge-pages-redesign/SPEC.md §1.
-->
<script lang="ts">
	import type { ResolvedPathname } from '$app/types';
	import { untrack } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import ImprovementStrip from '$lib/components/improvement/ImprovementStrip.svelte';
	import WaitingForYou, { isWaitingTab } from '$lib/components/improvement/WaitingForYou.svelte';
	import type {
		WaitingCount,
		WaitingCounts,
		WaitingTab
	} from '$lib/components/improvement/WaitingForYou.svelte';
	import LessonCandidateList from '$lib/components/improvement/LessonCandidateList.svelte';
	import { decideLesson } from '$lib/components/improvement/decideLesson';
	import CorrectionTrend from '$lib/components/improvement/CorrectionTrend.svelte';
	import LeftOut from '$lib/components/improvement/LeftOut.svelte';
	import RepeatedAsks from '$lib/components/improvement/RepeatedAsks.svelte';
	import ActionEffectTable from '$lib/components/improvement/ActionEffectTable.svelte';
	import DirectiveProposalsSection from '$lib/components/memory/DirectiveProposalsSection.svelte';
	import PartRoom from '$lib/components/improvement/PartRoom.svelte';
	import type { Columns } from '$lib/components/improvement/partRoom';
	import {
		approveLessonCandidate,
		getCorrectionTrend,
		getFinishChecks,
		getImprovementSummary,
		getRepeats,
		listActionEffects,
		listLessonCandidates,
		rejectLessonCandidate
	} from '$lib/api/improvement';
	import type { ImprovementSummary, RejectReason } from '$lib/api/improvement';
	import { listProposals } from '$lib/api/directiveProposals';
	import { LoadedPart } from '$lib/loadedPart.svelte';
	import type { ListOrder } from '$lib/suggestedOrder';
	import type { ImprovementPageData } from './+page';

	const { data }: { data: ImprovementPageData } = $props();

	/** In pixels; the container query of `.imp-work` below says the same. */
	const TWO_COLUMNS_FROM = 1200;

	let proposalOrder = $state<ListOrder>('default');

	// `+page.ts` starts every request and hands over the unanswered promises. Each part takes its
	// own once and from then on loads again by itself, so a later read of `data` must not reset it.
	const started = untrack(() => data);
	const candidates = new LoadedPart(started.candidates, listLessonCandidates);
	const proposals = new LoadedPart(started.proposals, () => listProposals('open', proposalOrder));
	const summary = new LoadedPart(started.summary, getImprovementSummary);
	const actions = new LoadedPart(started.actions, listActionEffects);
	const trend = new LoadedPart(started.trend, () => getCorrectionTrend({ weeks: 8 }));
	const repeats = new LoadedPart(started.repeats, () => getRepeats({ weeks: 12 }));
	const finishChecks = new LoadedPart(started.finishChecks, () => getFinishChecks());

	// A decided lesson keeps its row until the next page load (stable-list-ordering); this records
	// how each was decided so its band can say so and the counts leave it out.
	const decided = new SvelteMap<number, 'approved' | 'rejected'>();

	function waitingCount(list: { loading: boolean }, count: number | undefined): WaitingCount {
		return count ?? (list.loading ? 'loading' : null);
	}
	const counts = $derived<WaitingCounts>({
		lessons: waitingCount(
			candidates,
			candidates.value?.candidates.filter((c) => !decided.has(c.id)).length
		),
		directives: waitingCount(proposals, proposals.value?.proposals.length)
	});
	const week = $derived<ImprovementSummary['week'] | 'loading' | null>(
		summary.loading ? 'loading' : (summary.value?.week ?? null)
	);

	// The open tab lives in `?waiting=`. With no param the page opens on Lessons, or on Directives
	// when no lesson waits. That is chosen once, as soon as the counts allow it, and the Lessons
	// panel shows nothing until then; a count reaching 0 later never switches the tab.
	const initialParam = untrack(() => page.url.searchParams.get('waiting'));
	let pickedTab = $state<WaitingTab | null>(isWaitingTab(initialParam) ? initialParam : null);
	let openingTab = $state<WaitingTab | null>(null);
	const chosenTab = $derived(pickedTab ?? openingTab);
	const waitingTab = $derived<WaitingTab>(chosenTab ?? 'lessons');
	let width = $state(0);
	const columns = $derived<Columns>(width >= TWO_COLUMNS_FROM ? 2 : 1);

	// Lessons and Directives differ in height, so a tab that was asked for has a room of its own.
	const waitingRoom = $derived(pickedTab ?? 'waiting');
	const openList = $derived(waitingTab === 'lessons' ? candidates : proposals);

	$effect(() => {
		if (chosenTab !== null || counts.lessons === 'loading') return;
		if (counts.lessons !== 0) openingTab = 'lessons';
		else if (counts.directives !== 'loading')
			openingTab = counts.directives === 0 ? 'lessons' : 'directives';
	});

	$effect(() => {
		const param = page.url.searchParams.get('waiting');
		if (isWaitingTab(param)) pickedTab = param;
	});

	function setWaitingTab(tab: WaitingTab): void {
		pickedTab = tab;
		if (page.url.searchParams.get('waiting') === tab) return;
		void goto(resolve(`/sessions/improvement?waiting=${tab}`), {
			replace: true,
			reset: false
		});
	}

	function pickFromStrip(tab: WaitingTab): void {
		setWaitingTab(tab);
		document.getElementById('imp-waiting-hd')?.scrollIntoView({ block: 'start' });
	}

	function detailHrefFor(id: number): ResolvedPathname {
		return resolve(
			`sessions/improvement/lessons/${id}` as `sessions/improvement/lessons/${string}`
		);
	}

	async function showOlderFinds(): Promise<void> {
		const shown = finishChecks.value;
		const before = shown?.next_before;
		if (!shown || before === null || before === undefined) return;
		const older = await getFinishChecks({ days: shown.days, before });
		finishChecks.value = {
			...shown,
			found: [...shown.found, ...older.found],
			next_before: older.next_before
		};
	}

	async function approveCandidate(id: number): Promise<void> {
		const { as } = await decideLesson(id, 'approved', () => approveLessonCandidate(id));
		decided.set(id, as);
	}

	async function rejectCandidate(id: number, reason: RejectReason, note?: string): Promise<void> {
		const send = () => rejectLessonCandidate(id, reason, note);
		const { as } = await decideLesson(id, 'rejected', send);
		decided.set(id, as);
	}
</script>

<svelte:head><title>What the judge did — Sessions — mike</title></svelte:head>

<div class="imp-scroll" bind:clientWidth={width}>
	<div class="imp">
		<PageIntro
			level="h1"
			title="What the judge did"
			description="What mike did with the turns you corrected, what is waiting for you, and whether you are correcting Claude less."
		/>
		<ImprovementStrip
			{counts}
			{week}
			error={summary.error}
			latest={trend.loading ? 'loading' : (trend.value?.weekly.at(-1) ?? null)}
			onPick={pickFromStrip}
			onRetry={summary.reload}
		/>
		<div class="imp-work">
			<section class="imp-main" aria-labelledby="imp-waiting-hd">
				<h2 class="imp-h2" id="imp-waiting-hd">Waiting for you</h2>
				<PartRoom
					part={waitingRoom}
					{columns}
					arrived={chosenTab !== null && openList.arrived}
					failed={openList.error !== null}
				>
					<WaitingForYou {counts} bind:tab={() => waitingTab, setWaitingTab}>
						{#snippet lessons()}
							<LessonCandidateList
								candidates={candidates.value?.candidates ?? []}
								loading={candidates.loading || chosenTab === null}
								loadingLabel={candidates.loading ? undefined : 'Loading directives…'}
								error={candidates.error}
								{decided}
								{detailHrefFor}
								onApprove={approveCandidate}
								onReject={rejectCandidate}
								onRetry={candidates.reload}
							/>
						{/snippet}
						{#snippet directives()}
							<DirectiveProposalsSection
								proposals={proposals.value?.proposals ?? []}
								loading={proposals.loading}
								error={proposals.error}
								emptyText="No standing directives are waiting on you."
								onDecided={proposals.reload}
								onRetry={proposals.reload}
								order={proposalOrder}
								suggestedAccept={proposals.value?.suggested_accept}
								onOrderChange={(next) => {
									proposalOrder = next;
									void proposals.reload();
								}}
							/>
						{/snippet}
					</WaitingForYou>
				</PartRoom>
				<section class="imp-sub" aria-labelledby="imp-repeats-hd">
					<h2 class="imp-h2" id="imp-repeats-hd">What you keep saying</h2>
					<p class="imp-note">
						Things you have told Claude three or more times, across a week or more or in more than
						one project. If mike did each one itself, you would not have to say it again.
					</p>
					<PartRoom
						part="repeats"
						{columns}
						arrived={repeats.arrived}
						failed={repeats.error !== null}
					>
						<RepeatedAsks
							repeats={repeats.value}
							loading={repeats.loading}
							error={repeats.error}
							onRetry={repeats.reload}
						/>
					</PartRoom>
				</section>
				<section class="imp-sub" aria-labelledby="imp-left-out-hd">
					<h2 class="imp-h2" id="imp-left-out-hd">What sessions had left out</h2>
					<p class="imp-note">
						Before a session stops it can be held once and shown everything you asked. Each row is a
						session that then found something missing; open it to read all of it.
					</p>
					<PartRoom
						part="left-out"
						{columns}
						arrived={finishChecks.arrived}
						failed={finishChecks.error !== null}
					>
						<LeftOut
							checks={finishChecks.value}
							loading={finishChecks.loading}
							error={finishChecks.error}
							onRetry={finishChecks.reload}
							onShowOlder={showOlderFinds}
						/>
					</PartRoom>
				</section>
			</section>
			<!-- svelte-ignore a11y_no_noninteractive_tabindex (beside the lists the rail scrolls by itself, and nothing in it takes the focus until its parts arrive) -->
			<aside
				class="imp-rail"
				id="imp-better"
				aria-labelledby="imp-better-hd"
				tabindex={columns === 2 ? 0 : undefined}
			>
				<h2 class="imp-h2" id="imp-better-hd">Is it getting better</h2>
				<p class="imp-note">
					These numbers compare periods before and after each change. They are not a controlled
					experiment — other things can move at the same time.
				</p>
				<PartRoom part="trend" {columns} arrived={trend.arrived} failed={trend.error !== null}>
					<CorrectionTrend
						weekly={trend.value?.weekly ?? []}
						windowLabel="last 8 weeks"
						loading={trend.loading}
						error={trend.error}
						onRetry={trend.reload}
					/>
				</PartRoom>
				<PartRoom
					part="action-effects"
					{columns}
					arrived={actions.arrived}
					failed={actions.error !== null}
				>
					<ActionEffectTable
						actions={actions.value?.actions ?? []}
						loading={actions.loading}
						error={actions.error}
						onRetry={actions.reload}
					/>
				</PartRoom>
			</aside>
		</div>
	</div>
</div>

<style>
	.imp-scroll {
		height: 100%;
		min-height: 0;
		overflow-y: auto;
		background: var(--surface-bg);
		container-type: inline-size;
	}
	.imp {
		display: flex;
		flex-direction: column;
		gap: var(--space-5);
		max-width: 1600px;
		padding: var(--space-5) var(--space-6) var(--space-8);
	}
	.imp-work {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 24rem;
		gap: var(--space-5);
		align-items: start;
	}
	.imp-main,
	.imp-rail {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-width: 0;
	}
	.imp-sub {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		margin-top: var(--space-5);
		min-width: 0;
	}
	.imp-rail {
		position: sticky;
		top: var(--space-4);
		max-block-size: calc(100dvh - 44px - 2 * var(--space-4));
		overflow-y: auto;
	}
	.imp-rail:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: var(--space-2);
	}
	.imp-h2 {
		margin: 0;
		font-family: var(--font-display);
		font-size: var(--text-lg);
		font-weight: var(--weight-display);
		color: var(--text-strong);
	}
	.imp-note {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-2);
		line-height: var(--leading-body);
	}
	@container (max-width: 1199.98px) {
		.imp-work {
			grid-template-columns: minmax(0, 1fr);
		}
		.imp-rail {
			position: static;
			max-block-size: none;
			overflow-y: visible;
		}
	}
	@container (max-width: 719.98px) {
		.imp {
			padding: var(--space-4) var(--space-3) var(--space-6);
		}
	}
</style>
