<!--
@component
Two bands: the form that files a lesson by hand, under a topic and for the sessions that get it, and what
changed that before, with who or what did it. It draws no frame: its two sections are children of the
page's group. With room for it, who gets the lesson stands beside the topic and each change is one line.
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { resolve } from '$app/paths';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import TitleHint from '$lib/components/shared/TitleHint.svelte';
	import { formatDayClock } from '$lib/components/eval/evalReview';
	import { Button } from '$lib/components/ui/button';
	import { Field } from '$lib/components/ui/field';
	import * as RadioGroup from '$lib/components/ui/radio-group';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { NoAnswerError } from '$lib/api/decisions';
	import type { LessonFiledAs } from '$lib/api/improvement';
	import {
		fileLesson,
		getLessonChanges,
		type LessonChange,
		type LessonFiled,
		type LessonFiling
	} from '$lib/api/lessonFiling';
	import { Loaded, failureOf } from '$lib/decisions/loaded.svelte';
	import {
		AUDIENCE_CHOICES,
		causeWords,
		changeWords,
		filingChanges,
		savedSentence,
		storedAnyway,
		whoGetsIt
	} from './filingWords';

	interface Props {
		lessonId: number;
		/** How the lesson was filed when the page read it. */
		filing: LessonFiledAs;
		/** It was archived when the page read it. */
		archived: boolean;
		/** It was rejected on this page since, which archives it. */
		justRejected?: boolean;
	}

	const { lessonId, filing, archived, justRejected = false }: Props = $props();

	const uid = $props.id();
	const history = new Loaded<LessonChange[]>();

	// What was read when the page opened; from then on the form and its saves own it.
	// svelte-ignore state_referenced_locally
	let saved = $state.raw<LessonFiledAs>(filing);
	// svelte-ignore state_referenced_locally
	let topic = $state(filing.topic ?? '');
	// svelte-ignore state_referenced_locally
	let audience = $state(filing.audience);
	let saving = $state(false);
	let result = $state<{ text: string; refused: boolean } | null>(null);

	const forOneRole = $derived(saved.audience === 'stage_role');
	const topicChanged = $derived(topic.trim() !== (saved.topic ?? ''));
	const audienceChanged = $derived(!forOneRole && audience !== saved.audience);
	const canSave = $derived((topicChanged || audienceChanged) && !justRejected);
	const locked = $derived(saving || justRejected);
	const answer = $derived(
		justRejected
			? { text: 'The lesson is archived now, so it cannot be filed.', refused: false }
			: result
	);
	const changes = $derived(history.data === null ? null : filingChanges(history.data));

	onMount(readHistory);

	function readHistory(): void {
		void history.load(() => getLessonChanges(lessonId));
	}

	function typeTopic(typed: string): void {
		topic = typed;
		result = null;
	}

	function pickAudience(picked: string): void {
		audience = AUDIENCE_CHOICES.find((choice) => choice.value === picked)?.value ?? audience;
		result = null;
	}

	function whatDiffers(): LessonFiling {
		const differs: LessonFiling = {};
		if (topicChanged) differs.topic = topic.trim();
		if (audienceChanged && (audience === 'operator' || audience === 'any')) {
			differs.audience = audience;
		}
		return differs;
	}

	/** When the answer to a save was lost, the save may have been stored all the same. */
	async function fileOrFindOut(sent: LessonFiling): Promise<LessonFiled> {
		const before = history.data;
		try {
			return await fileLesson(lessonId, sent);
		} catch (err) {
			if (err instanceof NoAnswerError && before !== null) {
				const read = await history.load(() => getLessonChanges(lessonId));
				const found = read ? storedAnyway(lessonId, sent, before, history.data ?? []) : null;
				if (found !== null) return found;
			}
			throw err;
		}
	}

	async function save(event: SubmitEvent): Promise<void> {
		event.preventDefault();
		if (!canSave || saving) return;
		const sent = whatDiffers();
		const focused = document.activeElement;
		saving = true;
		result = null;
		try {
			const filed = await fileOrFindOut(sent);
			saved = {
				...saved,
				topic: filed.topic ?? saved.topic,
				audience: filed.audience ?? saved.audience
			};
			topic = saved.topic ?? '';
			audience = saved.audience;
			result = { text: savedSentence(sent, filed), refused: false };
			readHistory();
		} catch (err) {
			result = { text: failureOf(err).message, refused: true };
		}
		saving = false;
		await tick();
		// A field that is disabled while it is saved drops the focus.
		if (document.activeElement === document.body && focused instanceof HTMLElement) {
			focused.focus({ preventScroll: true });
		}
	}
</script>

<section aria-labelledby={`${uid}-filing`} data-slot="lesson-filing">
	<div class="band-hd band-hd--static">
		<h2 class="machine lf-hd" id={`${uid}-filing`}>Filing</h2>
		<TitleHint
			title="Filing"
			size={12}
			text="mike groups lessons by topic when it writes skills. Until it is decided who gets a lesson, only sessions you run yourself get it."
		/>
	</div>
	<div class="band-body lf-body">
		{#if archived}
			<p class="lf-note">An archived lesson cannot be filed.</p>
			<dl class="lf-as-filed">
				<dt>Topic</dt>
				<dd>{saved.topic ?? 'none'}</dd>
				<dt>Who gets it</dt>
				<dd>{whoGetsIt(saved)}</dd>
			</dl>
		{:else}
			<p class="lf-note">A change here applies at once and is kept as feedback.</p>
			<form class="lf-form" onsubmit={save}>
				<Field
					label="Topic"
					placeholder="No topic yet"
					autocomplete="off"
					spellcheck={false}
					disabled={locked}
					bind:value={() => topic, (typed) => typeTopic(typed ?? '')}
				/>
				<div class="lf-audience">
					<div class="lf-label">
						<span class="machine" id={`${uid}-audience`}>Who gets it</span>
						{#if saved.audience === null}
							<span class="lf-undecided">not decided yet</span>
						{/if}
					</div>
					{#if forOneRole}
						<p class="lf-role">
							{saved.role === null
								? 'Only sessions with one stage role.'
								: `Only sessions with the role ${saved.role}.`} This cannot be changed here.
						</p>
					{:else}
						<div class="edge lf-choices">
							<RadioGroup.Root
								name={`${uid}-audience-choice`}
								value={audience ?? ''}
								disabled={locked}
								onValueChange={pickAudience}
								aria-labelledby={`${uid}-audience`}
								class="mech-group"
							>
								{#each AUDIENCE_CHOICES as choice (choice.value)}
									<RadioGroup.Item {...choice} />
								{/each}
							</RadioGroup.Root>
						</div>
					{/if}
				</div>
				<div class="lf-save">
					<Button
						type="submit"
						variant="outline"
						aria-disabled={!canSave && !saving}
						aria-busy={saving}
					>
						Save
					</Button>
					<p class="lf-answer" class:lf-answer--refused={answer?.refused} role="status">
						{answer?.text ?? ''}
					</p>
				</div>
			</form>
		{/if}
	</div>
</section>

<section aria-labelledby={`${uid}-changes`} data-slot="lesson-filing-changes">
	<div class="band-hd band-hd--static">
		<h2 class="machine lf-hd" id={`${uid}-changes`}>Changes to its filing</h2>
	</div>
	<div class="band-body lf-body">
		{#if history.failure !== null && !history.busy}
			<LoadErrorBanner
				title="Could not load the changes"
				detail={history.failure.message}
				onRetry={readHistory}
			/>
		{/if}
		{#if changes === null}
			{#if history.failure === null || history.busy}
				<p class="lf-note" role="status">Loading the changes…</p>
				<Skeleton class="w-3/4" />
			{/if}
		{:else if changes.length === 0}
			<p class="lf-note">Its filing has not changed.</p>
		{:else}
			<ol class="lf-changes" role="list">
				{#each changes as change (change.id)}
					{@const words = changeWords(change)}
					{@const cause = causeWords(change.cause)}
					<li>
						<p class="lf-what">
							{words.name} <span class="lf-now">{words.now}</span>{#if words.was !== null}<span
									class="lf-was"
								>
									, was {words.was}
								</span>{/if}
						</p>
						<p class="lf-who">
							{#if cause.view !== null}
								<a class="lf-link" href={resolve(`/memory?topics=${cause.view}#topics`)}>
									{cause.text}
								</a>
							{:else}
								{cause.text}
							{/if}
							· {formatDayClock(change.changed_at) ?? change.changed_at}
						</p>
					</li>
				{/each}
			</ol>
		{/if}
	</div>
</section>

<style>
	.lf-hd {
		margin: 0;
		font-size: var(--text-xs);
		font-weight: var(--weight-body);
		color: var(--text-1);
	}
	.lf-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		container-type: inline-size;
	}
	.lf-form {
		display: grid;
		gap: var(--space-3);
	}
	@container (min-width: 640px) {
		.lf-form {
			grid-template:
				'topic audience' auto
				'save audience' 1fr / minmax(0, 1fr) minmax(0, 1fr);
			column-gap: var(--space-5);
		}
		.lf-audience {
			grid-area: audience;
		}
		.lf-save {
			grid-area: save;
		}
		.lf-changes li {
			display: flex;
			align-items: baseline;
			justify-content: space-between;
			gap: var(--space-4);
		}
		.lf-who {
			flex: none;
			max-width: 50%;
			text-align: right;
		}
	}
	.lf-note,
	.lf-role {
		margin: 0;
		font-size: var(--text-sm);
		line-height: var(--leading-body);
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.lf-role {
		color: var(--text-1);
	}
	.lf-as-filed {
		display: grid;
		grid-template-columns: max-content minmax(0, 1fr);
		gap: var(--space-1) var(--space-3);
		margin: 0;
		font-size: var(--text-sm);
		line-height: var(--leading-body);
	}
	.lf-as-filed dt {
		color: var(--text-3);
	}
	.lf-as-filed dd {
		margin: 0;
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
	.lf-audience {
		display: flex;
		flex-direction: column;
		gap: 6px;
		min-width: 0;
	}
	.lf-label {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-2);
		font-size: var(--text-xs);
		color: var(--text-2);
	}
	.lf-undecided {
		font-family: var(--font-mono);
		color: var(--text-3);
	}
	.lf-choices {
		--edge: var(--edge-sm);
		--edge-pad: 0px;
		--edge-line: var(--border-default);
		--edge-surface: var(--surface-bg);
	}
	.lf-save {
		display: flex;
		align-items: flex-start;
		gap: var(--space-3);
	}
	/* Room for two lines, the first level with the button's word, so that no answer moves the band below. */
	.lf-answer {
		--line: calc(1.4 * var(--text-xs));
		--lead: calc((var(--control-h) - var(--line)) / 2);
		flex: 1;
		box-sizing: border-box;
		min-width: 0;
		min-block-size: calc(var(--lead) + 2 * var(--line));
		margin: 0;
		padding-block-start: var(--lead);
		font-size: var(--text-xs);
		line-height: 1.4;
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
	.lf-answer--refused {
		color: var(--status-danger-fg);
	}
	.lf-changes {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.lf-what,
	.lf-who {
		margin: 0;
		color: var(--text-3);
		line-height: 1.5;
		overflow-wrap: anywhere;
	}
	.lf-what {
		font-size: var(--text-sm);
	}
	.lf-who {
		font-size: var(--text-xs);
	}
	.lf-now {
		color: var(--text-1);
	}
	.lf-was {
		color: var(--text-2);
	}
	.lf-link {
		color: var(--interactive-active-fg);
		text-underline-offset: var(--space-1);
	}
	.lf-link:hover {
		text-decoration: underline;
	}
	.lf-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
</style>
