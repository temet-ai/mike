<!--
@component
One pair of topics that may be the same. Its header says what mike found and toggles the pair; open, it
holds the answers it takes now, each with what it does, and the lessons of both topics in full, side by
side. An answer changes the words and moves nothing.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import PartPlaceholder from '$lib/components/improvement/PartPlaceholder.svelte';
	import { formatDay } from '$lib/components/eval/evalReview';
	import { Button } from '$lib/components/ui/button';
	import { disclose } from '$lib/components/ui/motion';
	import { NoAnswerError } from '$lib/api/decisions';
	import {
		decideTopicMerge,
		getTopicMergeLessons,
		getTopicMerges,
		type TopicMerge,
		type TopicMergeLesson
	} from '$lib/api/lessonFiling';
	import { Loaded, failureOf } from '$lib/decisions/loaded.svelte';
	import { projectNames } from '$lib/projectNames.svelte';
	import { scrollsItsText } from '$lib/scroll-utils';
	import {
		answersOf,
		betweenTopics,
		decidedSentence,
		emptySide,
		factsLine,
		lessonsBySide,
		lessonsWord,
		resultSentence,
		sideName,
		sidesDrawn,
		statusAfter
	} from './topicMergeWords';

	interface Props {
		merge: TopicMerge;
		/** An answer was stored: the pair as it is now, and the sentence that says what was done. */
		onAnswered: (merge: TopicMerge, sentence: string) => void;
	}

	const { merge, onAnswered }: Props = $props();

	const uid = $props.id();
	const lessons = new Loaded<TopicMergeLesson[]>();

	let open = $state(false);
	let header = $state<HTMLButtonElement | null>(null);
	let answerArea = $state<HTMLElement | null>(null);
	let saving = $state<boolean | null>(null);
	let refusal = $state<{ together: boolean; text: string } | null>(null);
	/** What the last answer given here did. Opened anew, the pair says who decided it and when. */
	let result = $state<string | null>(null);

	const decided = $derived(result ?? decidedSentence(merge));
	const answers = $derived(answersOf(merge));
	const sides = $derived(lessons.data === null ? null : lessonsBySide(merge, lessons.data));
	const drawn = $derived(sidesDrawn(sides?.from.length ?? 0, sides?.to.length ?? 0));

	function readLessons(): void {
		void lessons.load(() => getTopicMergeLessons(merge.id));
	}

	/** Starts the read before the press that opens the pair, so that the lessons are usually there. */
	function readAhead(): void {
		if (lessons.data === null && lessons.failure === null && !lessons.busy) readLessons();
	}

	function toggle(): void {
		open = !open;
		if (open && lessons.data === null && !lessons.busy) readLessons();
	}

	/** When the answer to a decision was lost, the decision may have been stored all the same. */
	async function decideOrFindOut(before: TopicMerge, together: boolean): Promise<TopicMerge> {
		try {
			return await decideTopicMerge(before.id, together);
		} catch (err) {
			const stored =
				err instanceof NoAnswerError
					? await getTopicMerges(statusAfter(before, together)).catch(() => [])
					: [];
			const found = stored.find((row) => row.id === before.id);
			if (found) return found;
			throw err;
		}
	}

	async function answer(together: boolean): Promise<void> {
		if (saving !== null) return;
		const before = merge;
		saving = together;
		refusal = null;
		try {
			const after = await decideOrFindOut(before, together);
			const focusWasHere = answerArea?.contains(document.activeElement) ?? false;
			saving = null;
			result = resultSentence(before, after);
			onAnswered(after, result);
			await tick();
			if (focusWasHere) header?.focus({ preventScroll: true });
		} catch (err) {
			saving = null;
			refusal = { together, text: failureOf(err).message };
		}
	}
</script>

{#snippet side(which: 'from' | 'to', items: TopicMergeLesson[])}
	{@const count = `· ${lessonsWord(items.length)}`}
	<section class="tmr-side" aria-labelledby={`${uid}-${which}`}>
		<h4
			class="tmr-side-hd"
			data-widest={`${sideName({ ...merge, status: 'merged' }, which)} ${count}`}
		>
			<span id={`${uid}-${which}`}>
				{sideName(merge, which)} <span class="tmr-count">{count}</span>
			</span>
		</h4>
		{#if items.length === 0}
			<p class="tmr-none">{emptySide(merge, which)}</p>
		{:else}
			<div
				class="tmr-scroll"
				role="group"
				aria-labelledby={`${uid}-${which}`}
				{@attach scrollsItsText}
			>
				<ol class="tmr-lessons" role="list">
					{#each items as lesson (lesson.id)}
						<li class="tmr-lesson">
							<MarkdownText text={lesson.text} />
							<p class="tmr-from">
								Lesson {lesson.id} · {lesson.kind} · {formatDay(lesson.created_at) ??
									lesson.created_at}
							</p>
						</li>
					{/each}
				</ol>
			</div>
		{/if}
	</section>
{/snippet}

<article data-slot="topic-merge-row" data-status={merge.status} data-merge-id={merge.id}>
	<h3 class="tmr-title">
		<button
			bind:this={header}
			type="button"
			class="band-hd tmr-hd"
			aria-expanded={open}
			aria-controls={`${uid}-body`}
			onpointerenter={readAhead}
			onfocus={readAhead}
			onclick={toggle}
		>
			<span class="tmr-names">
				<span class="tmr-name">{merge.from_topic}</span>
				{betweenTopics(merge)}
				<span class="tmr-name">{merge.to_topic}</span>
			</span>
			<span class="tmr-facts">{factsLine(merge, projectNames.label(merge.project_path))}</span>
		</button>
	</h3>
	{#if open}
		<div class="tmr-disc" id={`${uid}-body`} transition:disclose>
			<div class="tmr-disc-in">
				<div class="band-body tmr-body">
					<div
						bind:this={answerArea}
						class="tmr-answers"
						role="group"
						aria-label={`Whether ${merge.from_topic} and ${merge.to_topic} are the same topic`}
					>
						{#if decided !== null}
							<p class="tmr-decided" data-testid="topic-merge-decided">{decided}</p>
						{/if}
						{#each answers as option (option.together)}
							{@const refused = refusal?.together === option.together ? refusal.text : null}
							{@const saysId = `${uid}-says-${option.together}`}
							<Button
								size="sm"
								variant="outline"
								class="w-full"
								aria-describedby={saysId}
								aria-busy={saving === option.together}
								aria-disabled={saving !== null && saving !== option.together}
								onclick={() => void answer(option.together)}
							>
								{option.label}
							</Button>
							<div class="tmr-says" id={saysId}>
								{#if refused !== null}
									<p class="tmr-refused" role="alert">{refused}</p>
								{:else}
									<p>{option.does}</p>
								{/if}
							</div>
						{/each}
					</div>
					<div
						class="tmr-both"
						class:tmr-both--loading={lessons.busy && sides === null}
						data-testid="topic-merge-lessons"
					>
						{#if sides !== null}
							<div class="tmr-sides" class:tmr-sides--stacked={drawn.stacked}>
								{#each drawn.order as which (which)}
									{@render side(which, sides[which])}
								{/each}
							</div>
						{:else if lessons.failure !== null && !lessons.busy}
							<LoadErrorBanner
								title="Could not load the lessons of these topics"
								detail={lessons.failure.message}
								onRetry={readLessons}
							/>
						{:else}
							<PartPlaceholder label="Loading the lessons of both topics…" />
						{/if}
					</div>
				</div>
			</div>
		</div>
	{/if}
</article>

<style>
	.tmr-title {
		display: flex;
		margin: 0;
		font-weight: var(--weight-body);
	}
	.tmr-hd {
		flex-direction: column;
		align-items: flex-start;
		gap: var(--space-1);
	}
	/* The row cuts what is drawn outside it, so the ring goes inside. */
	.tmr-hd:focus-visible {
		outline-offset: -2px;
	}
	.tmr-names {
		max-inline-size: 100%;
		font-size: var(--text-md);
		font-weight: var(--weight-medium);
		color: var(--text-3);
		overflow-wrap: anywhere;
	}
	.tmr-name {
		color: var(--text-1);
	}
	.tmr-hd[aria-expanded='true'] .tmr-name {
		color: var(--interactive-active-fg);
	}
	.tmr-facts {
		max-inline-size: 100%;
		font-size: var(--text-xs);
		color: var(--text-3);
		overflow-wrap: anywhere;
	}
	.tmr-disc {
		display: grid;
	}
	.tmr-disc-in {
		min-width: 0;
		min-height: 0;
		overflow: hidden;
	}
	.tmr-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
		padding-block-start: var(--space-3);
	}
	/* Two rows in every status, each with room for two lines, so that no answer moves what is below. */
	.tmr-answers {
		--row: max(1.75rem, 2 * 1.4 * var(--text-sm));
		display: grid;
		grid-template-columns: max-content minmax(0, 1fr);
		grid-template-rows: repeat(2, minmax(var(--row), auto));
		align-items: center;
		gap: var(--space-2) var(--space-3);
		font-size: var(--text-sm);
		line-height: 1.4;
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.tmr-answers p {
		margin: 0;
	}
	.tmr-decided {
		grid-column: 1 / -1;
		color: var(--text-1);
	}
	.tmr-says .tmr-refused {
		color: var(--status-danger-fg);
	}
	/* Lessons that take less room than was held while they loaded close up over a moment. */
	.tmr-both {
		min-block-size: 0;
		transition: min-block-size var(--dur-2) var(--ease-io);
	}
	.tmr-both--loading {
		min-block-size: 12rem;
		transition: none;
	}
	.tmr-sides {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	.tmr-side {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		min-width: 0;
	}
	.tmr-side:first-child {
		padding-inline-end: var(--space-4);
	}
	.tmr-side:last-child {
		padding-inline-start: var(--space-4);
		border-inline-start: var(--hairline) solid var(--border-subtle);
	}
	/* The short side above the long one, whose lessons then stand two in a row. */
	.tmr-sides--stacked {
		grid-template-columns: minmax(0, 1fr);
		row-gap: var(--space-4);
	}
	.tmr-sides--stacked .tmr-side {
		padding-inline: 0;
	}
	.tmr-sides--stacked .tmr-side:last-child {
		padding-block-start: var(--space-4);
		border-inline-start: 0;
		border-block-start: var(--hairline) solid var(--border-subtle);
	}
	/* Its longest words, those once the two are merged, hold its height, so no answer moves a lesson. */
	.tmr-side-hd {
		display: grid;
		margin: 0;
		font-size: var(--text-sm);
		font-weight: var(--weight-medium);
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
	.tmr-side-hd > span,
	.tmr-side-hd::after {
		grid-area: 1 / 1;
		min-width: 0;
	}
	.tmr-side-hd::after {
		content: attr(data-widest);
		visibility: hidden;
	}
	.tmr-count {
		font-weight: var(--weight-body);
		color: var(--text-3);
	}
	.tmr-none {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--text-2);
	}
	/* The last lines fade while there is more below, and come back with the focus, whose ring a mask
	   would cut. */
	.tmr-scroll {
		max-block-size: 28rem;
		/* Room for the focus ring beside the text, which keeps its place. */
		margin-inline: calc(-1 * var(--space-2));
		padding-inline: var(--space-2);
		overflow-y: auto;
		scrollbar-width: thin;
		scrollbar-color: var(--border-strong) transparent;
	}
	.tmr-scroll:global([data-more]):not(:focus-visible) {
		mask-image: linear-gradient(#000 calc(100% - 2lh), transparent);
	}
	.tmr-scroll:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
	.tmr-lessons {
		margin: 0;
		padding: 0;
		list-style: none;
		font-size: var(--text-sm);
		line-height: var(--leading-body);
	}
	.tmr-lesson + .tmr-lesson {
		margin-block-start: var(--space-3);
		padding-block-start: var(--space-3);
		border-block-start: var(--hairline) solid var(--border-subtle);
	}
	.tmr-sides--stacked .tmr-lessons {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		column-gap: var(--space-5);
	}
	.tmr-sides--stacked .tmr-lesson {
		margin-block-start: 0;
		padding-block: var(--space-3);
		border-block-start: var(--hairline) solid var(--border-subtle);
	}
	/* One left over takes the whole row, instead of half of it. */
	.tmr-sides--stacked .tmr-lesson:last-child:nth-child(odd) {
		grid-column: 1 / -1;
	}
	.tmr-from {
		margin: var(--space-1) 0 0;
		font-size: var(--text-xs);
		color: var(--text-3);
	}
</style>
