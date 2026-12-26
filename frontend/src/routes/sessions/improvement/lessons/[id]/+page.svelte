<!--
@component
One lesson, waiting or decided: what its state is and what can still be done in it, the rule
(editable while it waits), every turn it came from as a row that opens to its whole texts, similar
earlier corrections, and once it is live how many sessions got it and what came of that.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import { ArrowLeft } from '@lucide/svelte';
	import { resolve } from '$app/paths';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import EvalQuote from '$lib/components/eval/EvalQuote.svelte';
	import { formatDay } from '$lib/components/eval/evalReview';
	import { Button } from '$lib/components/ui/button';
	import { disclose } from '$lib/components/ui/motion';
	import CaseRow from '$lib/components/improvement/CaseRow.svelte';
	import LessonFiling from '$lib/components/improvement/LessonFiling.svelte';
	import ReasonChoices from '$lib/components/improvement/ReasonChoices.svelte';
	import { decideLesson, type LessonAnswer } from '$lib/components/improvement/decideLesson';
	import { focusAfterAnswer } from '$lib/components/improvement/focusAfterAnswer';
	import {
		REJECT_LABEL,
		REJECT_NOTE,
		rejectReasons
	} from '$lib/components/improvement/rejectReasons';
	import EffectVerdict from '$lib/components/improvement/EffectVerdict.svelte';
	import {
		STATE_TITLE,
		lessonState,
		stateLine,
		supplyLine
	} from '$lib/components/improvement/lessonState';
	import { approveLessonCandidate, rejectLessonCandidate } from '$lib/api/improvement';
	import type {
		EvidenceCorrection,
		LessonDetail,
		LessonKind,
		LessonSource,
		RejectReason
	} from '$lib/api/improvement';
	import { failureOf } from '$lib/decisions/loaded.svelte';
	import { projectHref } from '$lib/projectHref';
	import type { LessonDetailPageData } from './+page';

	const { data }: { data: LessonDetailPageData } = $props();

	const SOURCE_TEXT: Record<LessonSource, string> = {
		judge: 'proposed by the judge',
		directive: 'from a directive you approved',
		carry: "from a session's note"
	};

	const KIND_WORD: Record<LessonKind, string> = {
		preference: 'Preference',
		correction: 'Correction',
		warning: 'Warning',
		convention: 'Convention'
	};

	const finds = $derived(data.lesson?.findCount ?? 0);
	const corrections = $derived(data.lesson?.correctionCount ?? 0);
	const isFind = $derived(finds > 0);
	const cameFrom = $derived.by(() => {
		const { lesson } = data;
		if (!lesson) return '';
		return [
			isFind || lesson.kind === 'correction' ? null : KIND_WORD[lesson.kind],
			finds > 0 ? `Left out ${finds === 1 ? 'once' : `${finds} times`}` : null,
			corrections > 0 ? `${corrections} correction${corrections === 1 ? '' : 's'}` : null,
			SOURCE_TEXT[lesson.source],
			formatDay(lesson.createdAt)
		]
			.filter((part) => part !== null)
			.join(' · ');
	});
	const rationaleHeading = $derived(
		isFind || (data.lesson?.cases.length ?? 0) > 1
			? 'Why the judge made this a rule'
			: 'Why the judge called this a correction'
	);

	type OpenKey = 'rationale' | 'similar';

	// editedText is user-editable scratch state seeded once from the loaded lesson text;
	// re-deriving from `data` would overwrite the operator's edit.
	// svelte-ignore state_referenced_locally
	let editedText = $state(data.lesson?.text ?? '');
	let open = $state<Record<OpenKey, boolean>>({
		rationale: false,
		similar: true
	});
	let rejecting = $state(false);
	let otherNote = $state('');
	let chosen = $state<RejectReason | null>(null);
	let saving = $state<'approve' | 'reject' | null>(null);
	let refusal = $state<{ of: LessonAnswer; text: string } | null>(null);
	let decided = $state.raw<{ as: LessonAnswer; lesson: LessonDetail } | null>(null);

	let decideBand = $state<HTMLElement | null>(null);
	let reasonsBand = $state<HTMLElement | null>(null);
	let rejectButton = $state<HTMLElement | null>(null);
	let answerText = $state<HTMLElement | null>(null);

	const textChanged = $derived((data.lesson?.text ?? '') !== editedText);
	/** It waited when the page was loaded; its two bands keep their place once it is decided. */
	const cameWaiting = $derived(data.lesson?.stage === 'raw');
	const locked = $derived(saving !== null || decided !== null);
	/** Why a reason was refused stands with the reasons, and under Approve once those are closed. */
	const refusedInBand = $derived(rejecting && refusal?.of === 'rejected');
	const shown = $derived(decided?.lesson ?? data.lesson);
	const lessonIs = $derived(shown ? lessonState(shown) : null);
	const answerWord = $derived.by(() => {
		if (decided?.as === 'approved') return 'Approved';
		return lessonIs === 'archived' ? 'Archived' : 'Rejected';
	});
	const title = $derived(lessonIs ? STATE_TITLE[lessonIs] : 'Lesson');

	function resetText(): void {
		editedText = data.lesson?.text ?? '';
	}

	/** The lesson as an answer that was just stored leaves it. */
	function decidedNow(lesson: LessonDetail, as: LessonAnswer): LessonDetail {
		const at = new Date().toISOString();
		return as === 'approved'
			? { ...lesson, stage: 'daily', approvedBy: 'operator', wentLiveAt: at }
			: {
					...lesson,
					stage: 'archived',
					archivedAt: at,
					archivedReason: 'rejected_by_operator'
				};
	}

	async function answer(asked: LessonAnswer, send: () => Promise<unknown>): Promise<void> {
		const { lesson } = data;
		if (lesson === null) return;
		saving = asked === 'approved' ? 'approve' : 'reject';
		refusal = null;
		try {
			const { as, read } = await decideLesson(lesson.id, asked, send);
			decided = { as, lesson: read ?? decidedNow(lesson, as) };
			// It had been approved already, so the reason picked here was not kept.
			if (as === 'approved') chosen = null;
			// A rejected lesson keeps the wording it had, so an edit does not stay on show.
			if (read !== null) editedText = read.text;
			else if (as === 'rejected') resetText();
			await tick();
			focusAfterAnswer([decideBand, reasonsBand], answerText);
		} catch (e) {
			refusal = { of: asked, text: failureOf(e).message };
		} finally {
			saving = null;
		}
	}

	function approve(id: number): void {
		if (locked) return;
		chosen = null;
		void answer('approved', () => approveLessonCandidate(id, textChanged ? editedText : undefined));
	}

	function reject(id: number, reason: RejectReason): void {
		if (locked) return;
		chosen = reason;
		const note = reason === 'other' ? otherNote.trim() || undefined : undefined;
		void answer('rejected', () => rejectLessonCandidate(id, reason, note));
	}

	async function toggleReject(): Promise<void> {
		if (locked) return;
		refusal = null;
		rejecting = !rejecting;
		await tick();
		// The reasons stand under both columns, which can be higher than the window.
		if (rejecting) reasonsBand?.scrollIntoView({ block: 'nearest' });
	}

	function closeOnEscape(event: KeyboardEvent): void {
		if (event.key !== 'Escape' || locked) return;
		rejecting = false;
		rejectButton?.focus();
	}

	function toggleOpen(key: OpenKey): void {
		open[key] = !open[key];
	}

	function quoteHeading(ev: EvidenceCorrection): string {
		const day = formatDay(ev.createdAt);
		return day ? `You wrote, ${day}` : 'You wrote';
	}

	function evidenceKey(e: EvidenceCorrection): string {
		return e.turnHref + e.createdAt;
	}
</script>

<svelte:head><title>{title} — Sessions — mike</title></svelte:head>

{#snippet evidenceBand(key: 'similar', label: string, items: EvidenceCorrection[])}
	{@const bodyId = `les-body-${key}`}
	<section aria-label={label}>
		<div class="band-hd-wrap">
			<button
				type="button"
				class="band-hd"
				aria-expanded={open[key]}
				aria-controls={bodyId}
				onclick={() => toggleOpen(key)}
			>
				<DisclosureMarker open={open[key]} size={10} />
				<span class="machine les-hd">{label}</span>
				<span class="band-hd__meta">{items.length}</span>
			</button>
		</div>
		{#if open[key]}
			<div class="les-disc" id={bodyId} transition:disclose>
				<div class="les-disc__in">
					{#each items as ev (evidenceKey(ev))}
						<div class="band-body les-ev">
							<a class="les-link les-ev-session" href={ev.turnHref}>{ev.sessionTitle}</a>
							<EvalQuote who="you" heading={quoteHeading(ev)}>
								<MarkdownText text={ev.correctingQuote} />
							</EvalQuote>
						</div>
					{/each}
				</div>
			</div>
		{/if}
	</section>
{/snippet}

<div class="old-scroll">
	<div class="old">
		<div class="old-head">
			{#if !data.error}
				<a class="les-back" href={resolve('/sessions/improvement')}>
					<ArrowLeft size={12} aria-hidden="true" />What the judge did
				</a>
			{/if}
			{#if shown}
				<PageIntro level="h1" {title}>
					{stateLine(shown)}
					{#if (lessonIs === 'rejected' || lessonIs === 'archived') && shown.projectPath}
						You can restore it from the archive on
						<a
							class="les-link les-link--inline"
							href={resolve(projectHref(null, shown.projectPath))}
						>
							its project's page
						</a>.
					{/if}
				</PageIntro>
			{:else}
				<PageIntro level="h1" {title} />
			{/if}
		</div>

		{#if data.error}
			<LoadErrorBanner
				title="Could not load this lesson."
				detail={data.error}
				backHref="/sessions/improvement"
				backLabel="Back to what the judge did"
			/>
		{:else if data.lesson}
			{@const lesson = data.lesson}

			<div class="les-work" class:les-work--decided={!cameWaiting}>
				<div class="les-spine edge mech-group">
					<section aria-labelledby="les-from-hd">
						<div class="band-hd band-hd--static">
							<h2 class="machine les-hd" id="les-from-hd">Where it came from</h2>
							<span class="band-hd__meta les-meta">{cameFrom}</span>
						</div>
						<div class="les-cases" data-testid="lesson-cases">
							{#each lesson.cases as one, i (i)}
								<CaseRow of={one} alone={lesson.cases.length === 1} />
							{:else}
								<p class="les-note les-pad">No turn is stored for this lesson.</p>
							{/each}
							{#if lesson.casesLeftOut > 0}
								<p class="les-note les-pad" data-testid="lesson-cases-left-out">
									{lesson.casesLeftOut} older {lesson.casesLeftOut === 1 ? 'one is' : 'ones are'} not
									shown.
								</p>
							{/if}
						</div>
					</section>

					<section aria-label={rationaleHeading}>
						<div class="band-hd-wrap">
							<button
								type="button"
								class="band-hd"
								aria-expanded={open.rationale}
								aria-controls="les-body-rationale"
								onclick={() => toggleOpen('rationale')}
							>
								<DisclosureMarker open={open.rationale} size={10} />
								<span class="machine les-hd">{rationaleHeading}</span>
							</button>
						</div>
						{#if open.rationale}
							<div class="les-disc" id="les-body-rationale" transition:disclose>
								<div class="les-disc__in">
									<div class="band-body">
										<MarkdownText class="les-rationale" text={lesson.judgeRationale} />
									</div>
								</div>
							</div>
						{/if}
					</section>

					{#if lesson.similarCorrections.length > 0}
						{@render evidenceBand(
							'similar',
							'Similar earlier corrections',
							lesson.similarCorrections
						)}
					{/if}

					{#if lesson.stage === 'daily' || lesson.stage === 'long_term'}
						<section aria-labelledby="les-live-hd">
							<div class="band-hd band-hd--static">
								<h2 class="machine les-hd" id="les-live-hd">Since it went live</h2>
							</div>
							<div class="band-body les-live">
								<p class="les-note les-note--strong" data-testid="lesson-supply">
									{supplyLine(lesson)}
								</p>
								{#if lesson.outcomes.judged > 0}
									<p class="les-note" data-testid="lesson-outcomes">
										Followed in {lesson.outcomes.used}, corrected anyway in {lesson.outcomes
											.correctedAnyway}, ignored in {lesson.outcomes.ignored}.
										{#if lesson.retirement === null}Lessons followed more often are sent first.{/if}
									</p>
								{/if}
								{#if lesson.retirement}
									<div class="les-note les-note--strong" data-testid="lesson-retired">
										<MarkdownText text={`No longer sent: ${lesson.retirement.reason}`} />
										{#if lesson.retirement.byLessonId !== null}
											<a
												class="les-link les-link--inline"
												href={resolve('/sessions/improvement/lessons/[id]', {
													id: String(lesson.retirement.byLessonId)
												})}
											>
												Read the newer lesson
											</a>
										{/if}
									</div>
								{/if}
								{#if lesson.effect?.status === 'measured'}
									<EffectVerdict effect={lesson.effect} />
								{/if}
							</div>
						</section>
					{/if}
				</div>

				<aside class="les-rail" aria-label="The decision">
					<div class="edge mech-group">
						<section aria-labelledby="les-rule-hd">
							<div class="band-hd band-hd--static">
								<h2 class="machine les-hd" id="les-rule-hd">The rule</h2>
								{#if cameWaiting}
									<button
										type="button"
										class="les-reset"
										class:les-reset--off={!textChanged || locked}
										onclick={resetText}
									>
										Reset to the judge's wording
									</button>
								{/if}
							</div>
							<div class="band-body les-rule-body">
								{#if cameWaiting}
									<textarea
										class="les-textarea"
										aria-labelledby="les-rule-hd"
										readonly={locked}
										bind:value={editedText}></textarea>
								{:else}
									<MarkdownText class="les-rule-static" text={lesson.text} />
								{/if}
							</div>
						</section>

						{#if cameWaiting}
							<section aria-labelledby="les-decide-hd">
								<div class="band-hd band-hd--static">
									<h2 class="machine les-hd" id="les-decide-hd">Decide</h2>
								</div>
								<div class="band-body les-decide" bind:this={decideBand}>
									<p class="les-note" data-testid="lesson-action-effect">
										Approve sends this rule to later sessions of its project, starting with their
										next message. Reject keeps it from ever being sent, and saves the reason you
										pick.
									</p>
									<div class="les-actions">
										{#if decided !== null}
											<p class="les-answer" tabindex="-1" bind:this={answerText}>
												{answerWord}
											</p>
										{:else}
											<Button
												class={saving === 'approve' ? 'aria-disabled:opacity-100' : undefined}
												aria-disabled={locked}
												aria-busy={saving === 'approve'}
												onclick={() => approve(lesson.id)}
											>
												Approve
											</Button>
											<Button
												bind:ref={rejectButton}
												variant="outline"
												aria-disabled={locked}
												aria-expanded={rejecting}
												aria-controls="les-reasons"
												onclick={() => void toggleReject()}
											>
												Reject
											</Button>
										{/if}
									</div>
									<p class="les-error">
										{#if refusal !== null && !refusedInBand}
											<span role="alert">{refusal.text}</span>
										{/if}
									</p>
									<span class="sr-only" role="status">
										{decided === null ? '' : `Lesson ${answerWord.toLowerCase()}.`}
									</span>
								</div>
							</section>
						{/if}
					</div>
				</aside>
			</div>

			{#if rejecting}
				<div
					class="edge mech-group les-reasons"
					id="les-reasons"
					role="presentation"
					bind:this={reasonsBand}
					onkeydown={closeOnEscape}
				>
					<div class="band-body les-reasons__in">
						<ReasonChoices
							label={REJECT_LABEL}
							layout="grid"
							choices={rejectReasons(isFind)}
							{chosen}
							{locked}
							saving={saving === 'reject'}
							error={refusedInBand ? (refusal?.text ?? null) : null}
							note={REJECT_NOTE}
							bind:noteText={otherNote}
							onPick={(reason) => reject(lesson.id, reason)}
							onNote={() => reject(lesson.id, 'other')}
						/>
					</div>
				</div>
			{/if}

			{#if lesson.filing}
				{#key lesson.id}
					<div class="edge mech-group">
						<LessonFiling
							lessonId={lesson.id}
							filing={lesson.filing}
							archived={lesson.stage === 'archived'}
							justRejected={decided?.as === 'rejected'}
						/>
					</div>
				{/key}
			{/if}
		{/if}
	</div>
</div>

<style>
	.old-scroll {
		height: 100%;
		min-height: 0;
		overflow-y: auto;
		container-type: inline-size;
		background: var(--surface-bg);
	}
	.old {
		display: flex;
		flex-direction: column;
		gap: var(--space-5);
		max-width: 1600px;
		padding: var(--space-5) var(--space-6) var(--space-8);
	}
	.old-head {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-3);
	}
	.les-back {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		font-size: var(--text-sm);
		color: var(--interactive-active-fg);
		text-underline-offset: var(--space-1);
	}
	.les-back:hover {
		text-decoration: underline;
	}
	.les-back:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.les-work {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 24rem;
		gap: var(--space-5);
		align-items: start;
	}
	.les-spine {
		align-self: stretch;
		min-width: 0;
	}
	.les-rail {
		position: sticky;
		top: var(--space-4);
		min-width: 0;
		max-block-size: calc(100dvh - 44px - 2 * var(--space-4));
		overflow-y: auto;
	}
	.les-hd {
		margin: 0;
		font-size: var(--text-xs);
		font-weight: var(--weight-body);
		color: var(--text-1);
	}
	.les-meta {
		white-space: normal;
		text-align: right;
		overflow-wrap: anywhere;
	}
	.les-cases > :global(*) {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.les-pad {
		padding: var(--space-3) var(--space-4);
	}
	.les-disc {
		display: grid;
	}
	.les-disc__in {
		min-height: 0;
		overflow: hidden;
	}
	.les-ev {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.les-ev + .les-ev {
		padding-top: var(--space-3);
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.les-ev-session {
		font-size: var(--text-sm);
		overflow-wrap: anywhere;
	}
	.les-spine :global(.les-rationale) {
		font-size: var(--text-sm);
		line-height: var(--leading-body);
	}
	.les-live {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.les-note {
		margin: 0;
		font-size: var(--text-sm);
		line-height: var(--leading-body);
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.les-note--strong {
		color: var(--text-1);
	}
	.les-link {
		color: var(--interactive-active-fg);
		text-underline-offset: var(--space-1);
		overflow-wrap: anywhere;
	}
	.les-link:hover,
	.les-link--inline {
		text-decoration: underline;
	}
	.les-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.les-rule-body,
	.les-decide {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.les-textarea {
		width: 100%;
		box-sizing: border-box;
		min-block-size: 4lh;
		field-sizing: content;
		padding: var(--space-2) var(--space-3);
		border: var(--hairline) solid var(--border-default);
		background: var(--surface-bg);
		color: var(--text-1);
		font: inherit;
		font-size: var(--text-md);
		line-height: var(--leading-body);
		resize: vertical;
	}
	.les-textarea:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.les-reset {
		margin-inline-start: auto;
		padding: 0;
		border: 0;
		background: none;
		font: inherit;
		font-size: var(--text-xs);
		color: var(--interactive-active-fg);
		text-decoration: underline;
		cursor: pointer;
	}
	.les-reset--off {
		visibility: hidden;
	}
	.les-reset:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.les-rail :global(.les-rule-static) {
		font-size: var(--text-md);
		font-weight: var(--weight-medium);
		line-height: var(--leading-body);
	}
	.les-actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		min-block-size: var(--control-h);
	}
	.les-answer {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-1);
	}
	.les-answer:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	/* Two lines are held, so a refusal does not move the bands below. */
	.les-error {
		margin: 0;
		min-block-size: 2lh;
		font-size: var(--text-xs);
		line-height: 1.4;
		overflow-wrap: anywhere;
		color: var(--status-danger-fg);
	}
	/* Three reasons in a row, so that the five fill two rows at the width of the page. */
	.les-reasons {
		--rc-column: 20rem;
		scroll-margin-block: var(--space-5);
	}
	.les-reasons__in {
		padding-block-start: var(--space-3);
	}
	/* With nothing to decide the rail holds a sentence or two: it goes above, as wide as the page. */
	.les-work--decided {
		grid-template-columns: minmax(0, 1fr);
	}
	.les-work--decided .les-rail {
		order: -1;
		position: static;
		max-block-size: none;
		overflow-y: visible;
	}
	/* A window of 1440 with the menu open leaves the page about 1170px: two columns still fit. */
	@container (max-width: 1099.98px) {
		.les-work {
			grid-template-columns: minmax(0, 1fr);
		}
		.les-rail {
			order: -1;
			position: static;
			max-block-size: none;
			overflow-y: visible;
		}
	}
	@container (max-width: 719.98px) {
		.old {
			padding: var(--space-4) var(--space-3) var(--space-6);
		}
	}
</style>
