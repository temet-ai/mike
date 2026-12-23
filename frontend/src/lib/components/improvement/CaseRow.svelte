<!--
@component
One turn a finding or a lesson rests on, as a band: the opening lines of what was missing or of the
correction, and under them, smaller, when, which session (a link to it) and which project. Opening
the band shows every text whole. `alone` leaves out the closed line and shows the texts at once,
for a lesson with a single case.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import EvalQuote from '$lib/components/eval/EvalQuote.svelte';
	import { formatDayClock } from '$lib/components/eval/evalReview';
	import { disclose } from '$lib/components/ui/motion';
	import type { CaseKind, SessionCase } from '$lib/api/improvement';
	import { firstLines } from './firstLines';
	import { projectLabelOf } from './groupByConversation';

	interface Props {
		of: SessionCase;
		alone?: boolean;
	}

	interface Words {
		said: string;
		notKept: string;
		asks: string;
		answer: string;
	}

	const { of, alone = false }: Props = $props();

	const WORDS: Record<CaseKind, Words> = {
		find: {
			said: 'What it had left out',
			notKept: 'What was missing is no longer stored.',
			asks: 'What it had been asked',
			answer: 'What it had said when it was done'
		},
		correction: {
			said: 'Your correction',
			notKept: 'The correction is no longer stored.',
			asks: 'You asked',
			answer: 'How the turn ended'
		},
		turn: {
			said: '',
			notKept: 'This turn is no longer stored.',
			asks: 'You asked',
			answer: 'How the turn ended'
		}
	};

	let open = $state(false);

	const words = $derived(WORDS[of.kind]);
	const bodyId = $derived(`case-${of.kind}-${of.turn_id}`);
	const sourceId = $derived(`case-source-${of.kind}-${of.turn_id}`);
	const lines = $derived(firstLines(of.said ?? (of.kind === 'turn' ? (of.asks ?? '') : '')));
</script>

{#snippet texts()}
	{#if of.kind !== 'turn'}
		<EvalQuote who={of.kind === 'find' ? 'claude' : 'you'} key heading={words.said}>
			<MarkdownText text={of.said ?? words.notKept} />
		</EvalQuote>
	{/if}
	{#if of.asks}
		<EvalQuote who="you" heading={words.asks}><MarkdownText text={of.asks} /></EvalQuote>
	{/if}
	{#if of.answer}
		<EvalQuote who="claude" heading={words.answer}><MarkdownText text={of.answer} /></EvalQuote>
	{/if}
{/snippet}

<article class="cr" class:cr--alone={alone} data-slot="case-row">
	{#if !alone}
		<h3 class="cr-hd">
			<button
				type="button"
				class="band-hd band-hd--top"
				aria-expanded={open}
				aria-controls={bodyId}
				aria-describedby={sourceId}
				onclick={() => (open = !open)}
			>
				<DisclosureMarker {open} size={10} />
				<span class="cr-lines">
					{#each lines as line, i (i)}
						<span class="cr-line">{line}</span>
					{:else}
						<span class="cr-line">{words.notKept}</span>
					{/each}
				</span>
			</button>
		</h3>
	{/if}
	<p class="cr-src" id={sourceId}>
		<span>{formatDayClock(of.at)}</span>
		<span>
			· <a class="cr-link" href={resolve(`sessions/${encodeURIComponent(of.session_id)}`)}>
				{of.session_title ?? 'Untitled session'}
			</a>
		</span>
		<span>· {projectLabelOf(of.project_path)}</span>
	</p>
	{#if alone}
		<div class="band-body cr-body">{@render texts()}</div>
	{:else if open}
		<div class="cr-fold" id={bodyId} transition:disclose>
			<div class="cr-clip">
				<div class="band-body cr-body">{@render texts()}</div>
			</div>
		</div>
	{/if}
</article>

<style>
	.cr {
		min-width: 0;
	}
	.cr-hd {
		display: flex;
		min-width: 0;
		margin: 0;
		font: inherit;
	}
	.cr-hd .band-hd {
		padding-bottom: var(--space-2);
	}
	.cr-lines {
		flex: 1;
		min-width: 0;
		font-size: var(--text-md);
		line-height: var(--leading-body);
		color: var(--text-1);
		text-align: left;
		text-wrap: wrap;
		overflow-wrap: anywhere;
	}
	.cr-line {
		display: block;
	}
	.cr-src {
		display: flex;
		flex-wrap: wrap;
		gap: 0 var(--space-2);
		margin: 0;
		/* under the text of the line above: its gutter, the marker and the gap after it */
		padding: 0 var(--space-4) var(--space-3) calc(var(--space-4) + 10px + var(--space-2));
		font-size: var(--text-xs);
		line-height: var(--leading-body);
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.cr--alone .cr-src {
		padding: var(--space-3) var(--space-4);
	}
	.cr-link {
		color: var(--interactive-active-fg);
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.cr-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.cr-fold {
		display: grid;
		grid-template-rows: 1fr;
	}
	.cr-clip {
		min-height: 0;
		overflow: hidden;
	}
	.cr-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
</style>
