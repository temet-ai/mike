<script lang="ts">
	import { tick, untrack } from 'svelte';
	import type { Question, Review, ReviewBody, ReviewCause } from '$lib/api/decisions';
	import { Button } from '$lib/components/ui/button';
	import { Field } from '$lib/components/ui/field';
	import * as RadioGroup from '$lib/components/ui/radio-group';
	import { Select } from '$lib/components/ui/select';
	import { reviewOptions } from '$lib/decisions/answers';
	import { formatCount, formatMoment } from '$lib/decisions/format';
	import { answerWord, CAUSES, causeWord } from '$lib/decisions/words';
	import Part from './Part.svelte';
	import Terms from './Terms.svelte';

	interface Props {
		questions: Record<string, Question>;
		reviews: Review[];
		/** Goes up each time the page's own button asks for the form. */
		asked?: number;
		/** False when the facts are not shown: a stored review can then only be read or removed. */
		canEdit?: boolean;
		/** Both answer null once the change is stored, or the sentence that says what went wrong. */
		onSave: (body: ReviewBody) => Promise<string | null>;
		onRemove: (questionKey: string) => Promise<string | null>;
		/** Cancelled without a review to go back to. */
		onClose?: () => void;
	}

	const {
		questions,
		reviews,
		asked = 0,
		canEdit = true,
		onSave,
		onRemove,
		onClose
	}: Props = $props();

	type Verdict = 'corrected' | 'excluded' | '';

	const keys = $derived(Object.keys(questions));
	let chosenKey = $state<string | null>(null);
	const questionKey = $derived(
		chosenKey ?? untrack(() => reviews[0]?.question_key) ?? keys[0] ?? ''
	);
	const review = $derived(reviews.find((r) => r.question_key === questionKey) ?? null);
	const options = $derived(
		questions[questionKey] === undefined ? [] : reviewOptions(questions[questionKey])
	);

	let editing = $state(false);
	let verdict = $state<Verdict>('');
	let answer = $state('');
	let cause = $state('');
	let remedy = $state('');
	let saving = $state(false);
	let removing = $state(false);
	let refusal = $state<string | null>(null);
	let form = $state<HTMLElement | null>(null);

	const showForm = $derived(review === null || editing);
	const ready = $derived(verdict !== '' && answer !== '' && cause !== '');

	function fill(from: Review | null): void {
		verdict = from === null ? '' : from.state === 'settled' ? 'corrected' : 'excluded';
		answer = from?.value ?? '';
		cause = from?.cause ?? '';
		remedy = from?.remedy ?? '';
		refusal = null;
		removing = false;
	}

	async function focusFirst(): Promise<void> {
		await tick();
		form?.scrollIntoView({ block: 'nearest' });
		form?.querySelector<HTMLElement>('select, input, textarea')?.focus();
	}

	function edit(): void {
		fill(review);
		editing = true;
		void focusFirst();
	}

	$effect(() => {
		if (asked > 0) untrack(edit);
	});

	function chooseQuestion(key: string): void {
		chosenKey = key;
		editing = false;
		fill(null);
	}

	function cancel(): void {
		editing = false;
		fill(null);
		if (review === null) onClose?.();
	}

	async function save(event: SubmitEvent): Promise<void> {
		event.preventDefault();
		if (!ready || saving) return;
		saving = true;
		refusal = null;
		const body: ReviewBody = {
			question_key: questionKey,
			...(verdict === 'corrected' ? { corrected: answer } : { excluded: answer }),
			cause: cause as ReviewCause,
			...(remedy.trim() === '' ? {} : { remedy: remedy.trim() })
		};
		const refused = await onSave(body);
		saving = false;
		if (refused === null) editing = false;
		else refusal = refused;
	}

	async function remove(): Promise<void> {
		saving = true;
		refusal = null;
		const refused = await onRemove(questionKey);
		saving = false;
		removing = false;
		if (refused === null) fill(null);
		else refusal = refused;
	}
</script>

{#snippet answerSelect(label: string)}
	<Select
		aria-label={label}
		bind:value={answer}
		options={[{ value: '', label: 'Choose an answer', disabled: true }, ...options]}
		disabled={saving}
	/>
{/snippet}

<Part title="Mistake">
	<p class="lede">
		This review is kept apart and never trains a model, because the page shows mike's answer while
		you review.
	</p>
	<div bind:this={form}>
		{#if keys.length > 1}
			<div class="which">
				<Select
					label="Question"
					value={questionKey}
					options={keys.map((key) => ({ value: key }))}
					disabled={saving}
					onchange={(event) => chooseQuestion(event.currentTarget.value)}
				/>
			</div>
		{/if}
		{#if showForm}
			<form onsubmit={save}>
				<div class="fields">
					<div>
						<span class="machine label" id="mistake-answer">Answer</span>
						<RadioGroup.Root
							name="mistake-verdict"
							bind:value={verdict}
							aria-labelledby="mistake-answer"
							disabled={saving}
							onValueChange={() => (answer = '')}
						>
							<RadioGroup.Item value="corrected" label="Right answer">
								{#if verdict === 'corrected'}{@render answerSelect('The right answer')}{/if}
							</RadioGroup.Item>
							<RadioGroup.Item value="excluded" label="Wrong answer">
								{#if verdict === 'excluded'}{@render answerSelect('The wrong answer')}{/if}
							</RadioGroup.Item>
						</RadioGroup.Root>
					</div>
					<Select
						label="Cause"
						bind:value={cause}
						options={[{ value: '', label: 'Choose a cause', disabled: true }, ...CAUSES]}
						disabled={saving}
					/>
				</div>
				<Field
					label="Change made"
					multiline
					rows={3}
					bind:value={remedy}
					placeholder="Issue, commit or what was changed"
					disabled={saving}
				/>
				<div class="actions">
					<Button type="submit" disabled={!ready || saving}>{saving ? 'Saving' : 'Save'}</Button>
					<Button variant="ghost" onclick={cancel} disabled={saving}>Cancel</Button>
				</div>
			</form>
		{:else if review !== null}
			<Terms>
				<dt>{review.state === 'settled' ? 'Right answer' : 'Wrong answer'}</dt>
				<dd>{answerWord(review.value)}</dd>
				<dt>Cause</dt>
				<dd>{causeWord(review.cause)}</dd>
				{#if review.remedy}
					<dt>Change made</dt>
					<dd class="remedy">{review.remedy}</dd>
				{/if}
				<dt>Reviewed</dt>
				<dd>{formatMoment(review.at)}</dd>
			</Terms>
			{#if review.checked_after > 0}
				<p class="after">
					Since this review: {formatCount(review.right_after)} of {formatCount(
						review.checked_after
					)} checked decisions right.
				</p>
			{/if}
			<div class="actions">
				{#if removing}
					<span class="ask">Remove this review?</span>
					<Button variant="destructive" onclick={() => void remove()} disabled={saving}>
						Remove
					</Button>
					<Button variant="ghost" onclick={() => (removing = false)} disabled={saving}>
						Cancel
					</Button>
				{:else}
					{#if canEdit}<Button variant="outline" onclick={edit}>Edit</Button>{/if}
					<Button variant="destructive" onclick={() => (removing = true)}>Remove</Button>
				{/if}
			</div>
		{/if}
		{#if refusal !== null}<p class="refusal" role="alert">{refusal}</p>{/if}
	</div>
</Part>

<style>
	.lede {
		margin-bottom: var(--space-4);
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.which {
		width: calc(50% - var(--space-2));
		margin-bottom: var(--space-4);
	}
	form {
		display: flex;
		flex-direction: column;
		gap: var(--space-4);
	}
	.fields {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		align-items: start;
		gap: var(--space-4);
	}
	.label {
		display: block;
		margin-bottom: 6px;
		color: var(--text-2);
		font-size: var(--text-xs);
	}
	.actions {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.refusal {
		margin-top: var(--space-3);
		color: var(--status-danger-fg);
		font-size: var(--text-sm);
		overflow-wrap: anywhere;
	}
	.after {
		margin-top: var(--space-3);
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.remedy {
		white-space: pre-wrap;
	}
	.ask {
		margin-right: var(--space-2);
		color: var(--text-1);
		font-size: var(--text-sm);
	}
	div > .actions {
		margin-top: var(--space-4);
	}
</style>
