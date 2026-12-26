<!--
@component
Reasons for one answer, each a button that sends it. The label starts a sentence and every button
ends it. In a line the reasons are plain text until their row (`data-answer-row`) is pointed at or
holds the focus; in a grid they are always framed, in columns of at least `--rc-column`. Nothing here changes size when a reason is
picked, saved or refused.
-->
<script module lang="ts">
	export interface ReasonChoice<V extends string> {
		value: V;
		text: string;
	}
</script>

<script lang="ts" generics="V extends string">
	import { Button } from '$lib/components/ui/button';
	import { Field } from '$lib/components/ui/field';
	import { cn } from '$lib/utils';

	interface Props {
		/** Starts the sentence the buttons end. It is the visible label and the group's name. */
		label: string;
		choices: readonly ReasonChoice<V>[];
		/** `line`: label and buttons in one line. `grid`: label above, buttons in columns. */
		layout?: 'line' | 'grid';
		/** The one pressed last. It stays marked while it is saved, after a refusal and once saved. */
		chosen?: V | null;
		/** Ignores every press: something in this row is being saved, or the answer is given. */
		locked?: boolean;
		/** The chosen reason is on its way. */
		saving?: boolean;
		/** `undefined` draws no line; a string or `null` always holds one line for a refusal. */
		error?: string | null;
		/** A last reason the person writes himself. `chosen` marks it when it is in no choice. */
		note?: { label: string; placeholder: string; send: string };
		noteText?: string;
		onPick: (value: V) => void;
		onNote?: () => void;
	}

	let {
		label,
		choices,
		layout = 'line',
		chosen = null,
		locked = false,
		saving = false,
		error,
		note,
		noteText = $bindable(''),
		onPick,
		onNote
	}: Props = $props();

	const labelId = $props.id();
	const noteChosen = $derived(chosen !== null && !choices.some((c) => c.value === chosen));

	function sendNote(event: SubmitEvent): void {
		event.preventDefault();
		if (!locked) onNote?.();
	}
</script>

{#snippet mark(isChosen: boolean)}
	{#if isChosen}<span class="sr-only">, chosen</span>{/if}
{/snippet}

<div
	role="group"
	aria-labelledby={labelId}
	class="rc"
	data-slot="reason-choices"
	data-layout={layout}
>
	<span id={labelId} class="rc-label">{label}</span>
	<div class="rc-choices">
		{#each choices as choice (choice.value)}
			{@const isChosen = choice.value === chosen}
			<Button
				size="sm"
				variant="outline"
				class={cn(
					'px-2 font-[family-name:var(--font-mono)] font-normal tracking-normal normal-case',
					layout === 'grid' &&
						'h-auto min-h-7 w-full justify-start py-1 text-left whitespace-normal',
					isChosen && 'aria-disabled:opacity-100'
				)}
				aria-disabled={locked}
				aria-busy={saving && isChosen}
				data-chosen={isChosen ? '' : undefined}
				onclick={() => {
					if (!locked) onPick(choice.value);
				}}
			>
				{choice.text}{@render mark(isChosen)}
			</Button>
		{/each}
	</div>
	{#if note}
		<form class="rc-note" onsubmit={sendNote}>
			<span class="rc-label">{note.label}</span>
			<div class="rc-write">
				<Field
					class="flex-1"
					aria-label={`${note.label}, ${note.placeholder}`}
					placeholder={note.placeholder}
					readonly={locked}
					bind:value={noteText}
				/>
				<Button
					type="submit"
					variant="outline"
					class={noteChosen ? 'aria-disabled:opacity-100' : undefined}
					aria-disabled={locked}
					aria-busy={saving && noteChosen}
					data-chosen={noteChosen ? '' : undefined}
				>
					{note.send}{@render mark(noteChosen)}
				</Button>
			</div>
		</form>
	{/if}
	{#if error !== undefined}
		<p class="rc-error">
			{#if error}<span role="alert">{error}</span>{/if}
		</p>
	{/if}
</div>

<style>
	.rc {
		display: flex;
		min-width: 0;
	}
	.rc[data-layout='line'] {
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-2);
	}
	.rc[data-layout='grid'] {
		flex-direction: column;
		gap: var(--space-2);
	}
	.rc-label {
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		color: var(--text-2);
	}
	.rc-choices {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1);
		min-width: 0;
	}
	.rc[data-layout='grid'] .rc-choices {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(100%, var(--rc-column, 17rem)), 1fr));
		align-items: stretch;
	}
	.rc-note {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-1) var(--space-3);
	}
	/* In the narrow rail the label goes above the field, which then keeps its width. */
	.rc-write {
		display: flex;
		flex: 1 1 17rem;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
	}
	.rc-error {
		flex: 1 0 100%;
		margin: 0;
		min-block-size: calc(1.4 * var(--text-xs));
		font-size: var(--text-xs);
		line-height: 1.4;
		color: var(--status-danger-fg);
		overflow-wrap: anywhere;
	}

	/* The Button draws its own frame and ring while it is pointed at or focused, so those are left out. */
	.rc-choices :global([data-button-root]:not(:hover, :focus-visible, [data-chosen])) {
		--aug-border-bg: var(--border-default);
		background: var(--surface-2);
		color: var(--text-1);
	}
	.rc[data-layout='line']
		.rc-choices
		:global([data-button-root]:not(:hover, :focus-visible, [data-chosen])) {
		--aug-border-bg: transparent;
		background: transparent;
		color: var(--text-2);
	}
	:global([data-answer-row]:is(:hover, :focus-within))
		.rc[data-layout='line']
		.rc-choices
		:global([data-button-root]:not(:hover, :focus-visible, [data-chosen])) {
		--aug-border-bg: var(--border-default);
		background: var(--surface-2);
		color: var(--text-1);
	}
	.rc-choices :global([data-button-root]:is(:hover, :focus-visible)) {
		color: var(--text-strong);
	}
	.rc :global([data-button-root][data-chosen]) {
		background: var(--interactive-active-bg);
		color: var(--interactive-active-fg);
	}
	.rc :global([data-button-root][data-chosen]:not(:hover, :focus-visible)) {
		--aug-border-bg: var(--interactive-active-border);
	}
</style>
