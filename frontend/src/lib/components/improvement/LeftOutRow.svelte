<!--
@component
One check that found something left out, as a band: the first line of what was missing, in full, and
under it, smaller, when, which session and which project, with a link to the session beside it.
Opening the band shows the whole of what it found missing and what the session had been asked, word
for word.
-->
<script lang="ts">
	import { resolve } from '$app/paths';
	import { ArrowUpRight } from '@lucide/svelte';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import EvalQuote from '$lib/components/eval/EvalQuote.svelte';
	import { formatWhen } from '$lib/components/eval/evalReview';
	import { disclose } from '$lib/components/ui/motion';
	import type { LeftOutFind } from '$lib/api/improvement';
	import { projectLabelOf } from './groupByConversation';

	interface Props {
		find: LeftOutFind;
	}

	const { find }: Props = $props();

	let open = $state(false);

	const bodyId = $derived(`left-out-${find.turn_id}`);
	const sourceId = $derived(`left-out-source-${find.turn_id}`);
	const title = $derived(find.session_title ?? 'Untitled session');
	const firstLine = $derived(find.missing.trimStart().split('\n', 1)[0]);
</script>

<article class="lor" data-slot="left-out-row">
	<div class="band-hd-wrap">
		<h3 class="lor-hd">
			<button
				type="button"
				class="band-hd band-hd--top"
				aria-expanded={open}
				aria-controls={bodyId}
				aria-describedby={sourceId}
				onclick={() => (open = !open)}
			>
				<DisclosureMarker {open} size={10} />
				<span class="lor-missing">{firstLine}</span>
			</button>
		</h3>
		<a
			class="lor-link"
			href={resolve(`sessions/${encodeURIComponent(find.session_id)}`)}
			aria-label={`Open the session: ${title}`}
		>
			Open the session <ArrowUpRight size={12} aria-hidden="true" />
		</a>
	</div>
	<p class="lor-src" id={sourceId}>
		<span>{formatWhen(find.at) ?? find.at}</span>
		<span>· {title}</span>
		<span>· {projectLabelOf(find.project_path)}</span>
	</p>
	{#if open}
		<div class="lor-fold" id={bodyId} transition:disclose>
			<div class="lor-clip">
				<div class="band-body lor-body">
					<EvalQuote who="claude" key heading="What it had left out">
						<MarkdownText text={find.missing} />
					</EvalQuote>
					<EvalQuote who="you" heading="What it had been asked">
						<p class="lor-asks">{find.asks}</p>
					</EvalQuote>
				</div>
			</div>
		</div>
	{/if}
</article>

<style>
	.lor {
		min-width: 0;
	}
	.lor-hd {
		display: flex;
		flex: 1;
		min-width: 0;
		margin: 0;
		font: inherit;
	}
	.lor-hd .band-hd:focus-visible {
		outline-offset: -2px;
	}
	.lor-missing {
		flex: 1;
		min-width: 0;
		font-size: var(--text-md);
		line-height: var(--leading-body);
		color: var(--text-1);
		text-align: left;
		text-wrap: wrap;
		overflow-wrap: anywhere;
	}
	.lor-src {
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
	.lor-link {
		display: inline-flex;
		flex: 0 0 auto;
		align-items: center;
		align-self: flex-start;
		gap: var(--space-1);
		padding: var(--space-3) var(--space-4) var(--space-3) var(--space-2);
		font-size: var(--text-xs);
		line-height: var(--leading-body);
		color: var(--interactive-active-fg);
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.lor-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
	.lor-fold {
		display: grid;
		grid-template-rows: 1fr;
	}
	.lor-clip {
		min-height: 0;
		overflow: hidden;
	}
	.lor-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.lor-asks {
		margin: 0;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
</style>
