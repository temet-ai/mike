<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { page } from '$app/state';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { ArrowLeft } from '@lucide/svelte';
	import {
		getDecisionPoints,
		getDecisionRecord,
		removeDecisionReview,
		reviewDecision,
		type RecordDetail,
		type Review,
		type ReviewBody
	} from '$lib/api/decisions';
	import MistakeForm from '$lib/components/decisions/MistakeForm.svelte';
	import PartRow from '$lib/components/decisions/PartRow.svelte';
	import RecordEvidence from '$lib/components/decisions/RecordEvidence.svelte';
	import RecordFacts from '$lib/components/decisions/RecordFacts.svelte';
	import RecordLeftOut from '$lib/components/decisions/RecordLeftOut.svelte';
	import RecordParts from '$lib/components/decisions/RecordParts.svelte';
	import RecordQuestions from '$lib/components/decisions/RecordQuestions.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import OverviewBand from '$lib/components/shared/OverviewBand.svelte';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import { Button } from '$lib/components/ui/button';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { answerSummary, tookEffect } from '$lib/decisions/answers';
	import { formatInstant, formatMs, NO_VALUE, questionText, windowOf } from '$lib/decisions/format';
	import { pointHref, recordHref, SHOWS } from '$lib/decisions/links';
	import { failureOf, Loaded, outcomeOf } from '$lib/decisions/loaded.svelte';
	import { onDecisionsRefresh } from '$lib/decisions/refresh';
	import { appliedWords, heldDecision, outcomeWords } from '$lib/decisions/words';
	import { resolvedPathWithSearch } from '$lib/resolveHref';

	const name = $derived(page.params.point ?? '');
	const idText = $derived(page.params.record ?? '');
	const id = $derived(Number(idText));
	const validId = $derived(Number.isInteger(id) && id > 0);
	const params = $derived(page.url.searchParams);
	const days = $derived(windowOf(params.get('days')));
	const show = $derived(SHOWS.find((s) => s.value === params.get('show'))?.value ?? 'all');

	const loaded = new Loaded<RecordDetail>();
	const record = $derived(loaded.data);
	const label = $derived(record?.label ?? name);
	const back = $derived(pointHref(name, { days, tab: 'decisions', show }));

	/** Whether the points list answers too: without it a 404 means this mike lacks the routes. */
	let routesMissing = $state(false);
	/** The reviews the server answered with after a change, until the record is read again. */
	let changed = $state<{ of: number; reviews: Review[] } | null>(null);

	async function load(): Promise<void> {
		if (!validId) return;
		const of = id;
		const ok = await loaded.load(() => getDecisionRecord(of));
		if (of !== id) return;
		if (ok) {
			routesMissing = false;
			changed = null;
			const home = loaded.data?.point;
			if (home !== undefined && home !== name)
				await goto(recordHref(home, of, { days, show }), { replace: true });
			return;
		}
		if (loaded.failure?.status !== 404) return;
		routesMissing = await getDecisionPoints(days).then(
			() => false,
			(err) => failureOf(err).status === 404
		);
	}

	$effect(() => {
		void id;
		untrack(() => {
			loaded.clear();
			changed = null;
			asked = 0;
			routesMissing = false;
			void load();
		});
	});
	onMount(() => onDecisionsRefresh(() => void load()));

	const questions = $derived(Object.entries(record?.questions ?? {}));
	/** Several questions take a table over the full width, one stands beside its facts. */
	const several = $derived(questions.length > 1 || (record?.items?.length ?? 0) > 1);
	function isReview(review: Review, body: ReviewBody): boolean {
		return (
			review.question_key === body.question_key &&
			review.value === (body.corrected ?? body.excluded) &&
			review.state === (body.corrected === undefined ? 'excluded' : 'settled') &&
			review.cause === body.cause &&
			(review.remedy ?? '') === (body.remedy ?? '')
		);
	}
	const intro = $derived.by(() => {
		if (record?.text_held) return heldDecision(record.text_held);
		const [first] = questions;
		if (questions.length === 1 && first) return questionText(first[1].instructions);
		return questions.length > 1 ? `${questions.length} questions about one case` : undefined;
	});
	const reviews = $derived(
		changed !== null && changed.of === id ? changed.reviews : (record?.reviews ?? [])
	);

	/** How often the reader asked for the review form. Each ask puts the focus into it. */
	let asked = $state(0);
	const provenWrong = $derived(
		(record?.later ?? []).some((entry) => entry.group === 'proven' && entry.verdict === 'wrong')
	);
	// The form needs to know what was on offer, and a mike without reviews sends no list of them.
	// Nobody can judge an answer without its facts. A review from before stays, and can be removed.
	const canReview = $derived(
		record?.reviews !== undefined && questions.length > 0 && !record.text_held
	);
	const showReview = $derived(reviews.length > 0 || (canReview && (provenWrong || asked > 0)));

	/** Shows the reviews mike answered with or, when that answer got lost, those it has now. */
	async function change(
		run: () => Promise<Review[]>,
		isMade: (reviews: Review[]) => boolean,
		words: Parameters<typeof outcomeOf>[2]
	): Promise<string | null> {
		const of = id;
		let now: Review[] = [];
		const refused = await outcomeOf(
			async () => {
				now = await run();
			},
			async () => {
				now = (await getDecisionRecord(of)).reviews ?? [];
				return isMade(now);
			},
			words
		);
		if (refused !== null) return refused;
		changed = { of, reviews: now };
		void load();
		return null;
	}
	const save = (body: ReviewBody) =>
		change(
			() => reviewDecision(id, body),
			(now) => now.some((review) => isReview(review, body)),
			{
				failed: 'Could not save the review',
				undone: 'The review is not saved.',
				unsure: 'the review may not be saved. Save it again in a moment.'
			}
		);
	const remove = async (questionKey: string) => {
		const refused = await change(
			() => removeDecisionReview(id, questionKey),
			(now) => !now.some((review) => review.question_key === questionKey),
			{
				failed: 'Could not remove the review',
				undone: 'The review is still there.',
				unsure: 'the review may still be there. Remove it again in a moment.'
			}
		);
		if (refused === null) asked = 0;
		return refused;
	};

	const arrived = $derived(tookEffect(record?.items));
	const facts = $derived([
		{
			label: 'Model answered',
			value: record === null ? NO_VALUE : (answerSummary(record) ?? outcomeWords(record.outcome))
		},
		{ label: 'mike did', value: record === null ? NO_VALUE : appliedWords(record.applied) },
		{ label: 'Took effect', value: arrived === null ? NO_VALUE : arrived ? 'Yes' : 'No' },
		{ label: 'Time', value: formatMs(record?.latency_ms) }
	]);
	const session = $derived(record?.session?.uuid);
	const requestId = $derived(record?.request_id ?? null);
</script>

<svelte:head><title>Decision {idText} — {label} — mike</title></svelte:head>

<section class="record" data-slot="decision-record-page">
	<a class="link back" href={back}><ArrowLeft size={14} aria-hidden="true" />{label}</a>

	<!-- What is on screen stays, with a review that is being written, whatever a later read says. -->
	{#if !validId || (loaded.failure?.status === 404 && !routesMissing)}
		<LoadErrorBanner title="Decision {idText} is not kept" backHref={back} backLabel={label} />
	{:else if loaded.failure !== null && routesMissing}
		<LoadErrorBanner
			title="This mike has no decisions data"
			detail="The page is newer than the running mike. Deploy the current build, then retry."
			onRetry={() => void load()}
		/>
	{:else if loaded.failure !== null}
		<LoadErrorBanner
			title="Could not load decision {idText}"
			detail={loaded.failure.message}
			onRetry={() => void load()}
			backHref={back}
			backLabel={label}
		/>
	{/if}
	{#if validId && (loaded.failure === null || record !== null)}
		<PageIntro title="Decision {idText}" level="h1" description={intro}>
			{#snippet actions()}
				{#if canReview}
					<Button variant="outline" onclick={() => (asked += 1)}>
						{reviews.length > 0 ? 'Edit review' : 'Mark as a mistake'}
					</Button>
				{/if}
			{/snippet}
		</PageIntro>

		{#if record === null}
			<!-- The question above decides where the rest starts, so none of it stands here before it is known. -->
			<div class="edge mech-group" style:--edge-pad="1px" aria-busy="true">
				<p class="sr-only" role="status">Loading decisions</p>
				<div class="waiting">
					{#each { length: 6 }, i (i)}
						<Skeleton style="width: {i % 2 === 0 ? 46 : 34}%" />
					{/each}
				</div>
			</div>
		{:else}
			<OverviewBand label="This decision" {facts}>
				{formatInstant(record.at)}{#if record.machine}&nbsp;on {record.machine}{/if}
				{#if session}
					<span class="links">
						<a class="link" href={resolve('/sessions/[sessionId]', { sessionId: session })}>
							Session
						</a>
						{#if requestId !== null}
							<a
								class="link"
								href={resolve('/sessions/[sessionId]/requests/[requestId]', {
									sessionId: session,
									requestId: String(requestId)
								})}
							>
								Request
							</a>
							{#if record.operator_turn_id}
								<a
									class="link"
									href={resolvedPathWithSearch(
										resolve('/sessions/[sessionId]', { sessionId: session }),
										`?request=${requestId}`
									)}
								>
									Turn
								</a>
							{/if}
						{/if}
					</span>
				{/if}
			</OverviewBand>

			<div class="edge mech-group" style:--edge-pad="1px">
				{#if several}
					<RecordQuestions {record} />
					{#if !record.text_held}<RecordFacts {record} />{/if}
					<PartRow>
						<RecordLeftOut {record} />
						<RecordEvidence later={record.later} several />
					</PartRow>
				{:else}
					<!-- A later read can hold the text back, or show it again. -->
					{#key `${id}/${record.text_held ?? ''}`}<RecordParts {record} />{/key}
				{/if}
				{#if showReview}
					{#key id}
						<MistakeForm
							questions={record.questions}
							{reviews}
							{asked}
							canEdit={canReview}
							onSave={save}
							onRemove={remove}
							onClose={() => (asked = 0)}
						/>
					{/key}
				{/if}
			</div>
		{/if}
	{/if}
</section>

<style>
	.record {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		min-width: 0;
		padding: var(--space-4);
	}
	.link {
		color: var(--interactive-active-fg);
		text-decoration: none;
	}
	.link:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.back {
		display: inline-flex;
		align-items: center;
		align-self: flex-start;
		gap: var(--space-1);
		font-size: var(--text-sm);
		overflow-wrap: anywhere;
	}
	.links {
		display: flex;
		gap: var(--space-4);
		margin-top: var(--space-1);
	}
	.waiting {
		display: flex;
		flex-direction: column;
		gap: var(--space-5);
		padding: var(--space-4);
	}
</style>
