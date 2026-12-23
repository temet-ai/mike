<!--
@component
One lesson, waiting or decided: what its state is and what can still be done in it, the rule
(editable while it waits), every turn it came from as a row that opens to its whole texts, similar
earlier corrections, and once it is live how many sessions got it and what came of that.
-->
<script lang="ts">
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
		LessonKind,
		LessonSource,
		RejectReason
	} from '$lib/api/improvement';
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
	const corrections = $derived((data.lesson?.evidenceCount ?? 0) - finds);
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
		isFind ? 'Why the judge made this a rule' : 'Why the judge called this a correction'
	);
	const REASONS = $derived<{ reason: RejectReason; text: string }[]>([
		{
			reason: 'not_a_correction',
			text: isFind ? 'Nothing was left out here' : "This wasn't something I was correcting"
		},
		{ reason: 'too_specific', text: 'Too specific to be a general rule' },
		{ reason: 'wrong', text: 'Just wrong' },
		{ reason: 'other', text: 'Something else' }
	]);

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
	let showOtherNote = $state(false);
	let otherNote = $state('');
	let saving = $state<'approve' | RejectReason | null>(null);
	let decisionError = $state<string | null>(null);
	let decided = $state<{ as: 'approved' | 'rejected'; at: string } | null>(null);

	const textChanged = $derived((data.lesson?.text ?? '') !== editedText);
	const isEditable = $derived(data.lesson?.stage === 'raw' && decided === null);
	const shown = $derived.by(() => {
		if (!data.lesson || decided === null) return data.lesson;
		return decided.as === 'approved'
			? {
					...data.lesson,
					stage: 'daily' as const,
					approvedBy: 'operator' as const,
					wentLiveAt: decided.at
				}
			: {
					...data.lesson,
					stage: 'archived' as const,
					archivedAt: decided.at,
					archivedReason: 'rejected_by_operator'
				};
	});
	const lessonIs = $derived(shown ? lessonState(shown) : null);
	const title = $derived(lessonIs ? STATE_TITLE[lessonIs] : 'Lesson');
	const shownRule = $derived(decided?.as === 'approved' ? editedText : (data.lesson?.text ?? ''));

	function resetText(): void {
		editedText = data.lesson?.text ?? '';
	}

	async function approve(): Promise<void> {
		if (!data.lesson) return;
		saving = 'approve';
		decisionError = null;
		try {
			await approveLessonCandidate(data.lesson.id, textChanged ? editedText : undefined);
			decided = { as: 'approved', at: new Date().toISOString() };
			rejecting = false;
		} catch (e) {
			decisionError = e instanceof Error ? e.message : String(e);
		} finally {
			saving = null;
		}
	}

	function toggleReject(): void {
		rejecting = !rejecting;
		if (!rejecting) showOtherNote = false;
	}

	function toggleOpen(key: OpenKey): void {
		open[key] = !open[key];
	}

	function quoteHeading(ev: EvidenceCorrection): string {
		const day = formatDay(ev.createdAt);
		return day ? `You wrote, ${day}` : 'You wrote';
	}

	async function reject(reason: RejectReason): Promise<void> {
		if (!data.lesson) return;
		if (reason === 'other' && !showOtherNote) {
			showOtherNote = true;
			return;
		}
		saving = reason;
		decisionError = null;
		try {
			await rejectLessonCandidate(
				data.lesson.id,
				reason,
				reason === 'other' ? otherNote : undefined
			);
			decided = { as: 'rejected', at: new Date().toISOString() };
			rejecting = false;
			showOtherNote = false;
		} catch (e) {
			decisionError = e instanceof Error ? e.message : String(e);
		} finally {
			saving = null;
		}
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

			<div class="les-work">
				<div class="les-spine edge mech-group">
					<section aria-labelledby="les-from-hd">
						<div class="band-hd band-hd--static">
							<h2 class="machine les-hd" id="les-from-hd">Where it came from</h2>
							<span class="band-hd__meta les-meta">{cameFrom}</span>
						</div>
						<div class="les-cases" data-testid="lesson-cases">
							{#each lesson.cases as one (`${one.kind}-${one.turn_id}`)}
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
								{#if lesson.retirement}
									<p class="les-note les-note--strong" data-testid="lesson-retired">
										{lesson.retirement.kind === 'superseded'
											? 'Superseded: no longer supplied.'
											: 'Retired from supply by its outcome record.'}
										{lesson.retirement.reason} Search still finds it.
										{#if lesson.retirement.byLessonId !== null}
											<a
												href={resolve('/sessions/improvement/lessons/[id]', {
													id: String(lesson.retirement.byLessonId)
												})}
											>
												Read the newer lesson
											</a>
										{/if}
									</p>
								{/if}
								{#if lesson.outcomes.judged > 0}
									<p class="les-note" data-testid="lesson-outcomes">
										Followed in {lesson.outcomes.used}, corrected anyway in {lesson.outcomes
											.correctedAnyway}, ignored in {lesson.outcomes.ignored}. Lessons followed more
										often are sent first.
									</p>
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
							</div>
							<div class="band-body les-rule-body">
								{#if isEditable}
									<textarea
										class="les-textarea"
										aria-labelledby="les-rule-hd"
										bind:value={editedText}></textarea>
									<button
										type="button"
										class="les-reset"
										class:les-reset--off={!textChanged}
										onclick={resetText}
									>
										Reset to the judge's wording
									</button>
								{:else}
									<MarkdownText class="les-rule-static" text={shownRule} />
								{/if}
							</div>
						</section>

						{#if isEditable || decided !== null}
							<section aria-labelledby="les-decide-hd">
								<div class="band-hd band-hd--static">
									<h2 class="machine les-hd" id="les-decide-hd">Decide</h2>
								</div>
								<div class="band-body les-decide">
									{#if decided !== null}
										<p class="les-note">Saved. You can leave this page.</p>
									{:else}
										<p class="les-note" data-testid="lesson-action-effect">
											Approve sends this rule to later sessions of its project, starting with their
											next message. Reject keeps it from ever being sent, and saves the reason you
											pick.
										</p>
										<div class="les-actions">
											<Button
												variant="default"
												disabled={saving !== null}
												aria-busy={saving === 'approve'}
												onclick={() => void approve()}
											>
												Approve
											</Button>
											<Button
												variant="outline"
												disabled={saving !== null}
												aria-expanded={rejecting}
												aria-controls="les-reasons"
												onclick={toggleReject}
											>
												Reject
											</Button>
										</div>
										{#if rejecting}
											<fieldset class="les-reasons" id="les-reasons">
												<legend class="les-legend">Why reject it?</legend>
												<div class="les-reason-row">
													{#each REASONS as r (r.reason)}
														<Button
															size="sm"
															variant="outline"
															disabled={saving !== null}
															aria-busy={saving === r.reason}
															aria-expanded={r.reason === 'other' ? showOtherNote : undefined}
															onclick={() => void reject(r.reason)}
														>
															{r.text}
														</Button>
													{/each}
												</div>
												{#if showOtherNote}
													<div class="les-reason-row">
														<input
															class="les-note-input"
															type="text"
															placeholder="Say why (optional)"
															aria-label="Why you're rejecting this lesson"
															bind:value={otherNote}
														/>
														<Button
															size="sm"
															variant="default"
															disabled={saving !== null}
															aria-busy={saving === 'other'}
															onclick={() => void reject('other')}
														>
															Reject
														</Button>
													</div>
												{/if}
											</fieldset>
										{/if}
										{#if decisionError}
											<p class="les-error" role="alert">{decisionError}</p>
										{/if}
									{/if}
								</div>
							</section>
						{/if}
					</div>
				</aside>
			</div>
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
		min-block-size: 6lh;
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
		align-self: flex-start;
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
	.les-actions,
	.les-reason-row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.les-reasons {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
		margin: 0;
		padding: 0;
		border: 0;
	}
	.les-legend {
		padding: 0;
		margin-bottom: var(--space-2);
		font-size: var(--text-xs);
		color: var(--text-2);
	}
	.les-note-input {
		flex: 1 1 12rem;
		min-width: 0;
		padding: var(--space-1) var(--space-2);
		border: var(--hairline) solid var(--border-default);
		background: var(--surface-bg);
		color: var(--text-1);
		font: inherit;
		font-size: var(--text-xs);
	}
	.les-note-input:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.les-error {
		margin: 0;
		font-size: var(--text-xs);
		color: var(--status-danger-fg);
	}
	@container (max-width: 1199.98px) {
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
