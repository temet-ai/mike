<script lang="ts">
	import { ArrowDown, Check } from '@lucide/svelte';
	import type { BlindAnswer, BlindState, SessionName } from '$lib/api/blindChecks';
	import Part from '$lib/components/decisions/Part.svelte';
	import { localTimes } from '$lib/decisions/format';
	import { isOpen, lineStart } from './words';

	/** The lines that answer a check, to be typed in its session. Nothing here sends an answer. */
	interface Props {
		number: number;
		session: Pick<SessionName, 'name' | 'project'>;
		answers: BlindAnswer[];
		state: BlindState | null;
	}

	const { number, session, answers, state: now }: Props = $props();

	const given = $derived(now?.state === 'stored' ? now.answer : null);
	const over = $derived(!isOpen(now));

	/** How many lines end below the edge of their box. */
	let below = $state(0);
	const PADDING = 5;
	function countBelow(box: HTMLElement): () => void {
		const count = () => {
			const edge = box.getBoundingClientRect().bottom + PADDING;
			below = [...box.children].filter((line) => line.getBoundingClientRect().bottom > edge).length;
		};
		const sizes = new ResizeObserver(count);
		sizes.observe(box);
		for (const line of box.children) sizes.observe(line);
		box.addEventListener('scroll', count, { passive: true });
		return () => {
			sizes.disconnect();
			box.removeEventListener('scroll', count);
		};
	}
</script>

<div class="reply" data-slot="check-reply">
	<Part title="Your reply">
		<div class="where" data-over={over ? '' : undefined} data-motion="select">
			<p>Type one of these lines in the session</p>
			<p class="where__session">
				<span class="where__name" data-motion="select">{session.name}</span>
				{#if session.project !== null}<span class="where__project">{session.project}</span>{/if}
			</p>
			<p>By hand and on its own. A pasted line does not count.</p>
		</div>
		<!-- svelte-ignore a11y_no_noninteractive_tabindex (a scroll area must take keys) -->
		<div class="lines" tabindex="0" role="group" aria-label="Lines to type" {@attach countBelow}>
			{#each answers as { answer, description } (answer)}
				<div
					class="line"
					data-over={over ? '' : undefined}
					data-given={given === answer ? '' : undefined}
				>
					<div class="line__say" data-motion="select">
						<span class="line__words">
							<span class="line__start">{lineStart(number)}</span>
							<strong data-motion="select">
								{answer}
							</strong>
						</span>
						<span class="line__mark">
							{#if given === answer}
								<Check size={14} aria-hidden="true" /><span class="sr-only">stored</span>
							{/if}
						</span>
					</div>
					{#if description}<p class="line__means" data-motion="select">
							{localTimes(description)}
						</p>{/if}
				</div>
			{/each}
		</div>
		<div class="known" data-over={over ? '' : undefined} data-motion="select">
			<p>If you already know what mike decided, answer unsure.</p>
			{#if below > 0}
				<span class="known__more">
					<ArrowDown size={12} aria-hidden="true" />{below} more<span class="sr-only">
						lines below
					</span>
				</span>
			{/if}
		</div>
	</Part>
</div>

<style>
	.reply,
	.reply > :global([data-slot='decision-part']) {
		display: flex;
		flex-direction: column;
		min-height: 0;
	}
	.reply > :global([data-slot='decision-part']) > :global(*) {
		flex: none;
	}
	.where,
	.known {
		color: var(--text-2);
		font-size: var(--text-sm);
		line-height: 1.5;
	}
	.where__session {
		font-size: var(--text-md);
		overflow-wrap: anywhere;
	}
	.where__name {
		margin-right: var(--space-2);
		color: var(--text-strong);
		font-weight: var(--weight-medium);
	}
	.where__project {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.where[data-over],
	.where[data-over] .where__name,
	.known[data-over] {
		color: var(--text-3);
	}
	.known {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.known__more {
		display: inline-flex;
		flex: none;
		align-items: center;
		gap: 2px;
		color: var(--text-strong);
		font-weight: var(--weight-medium);
	}
	.reply .lines.lines {
		flex: 0 1 auto;
	}
	.lines {
		min-height: 96px;
		margin-block: var(--space-2);
		overflow-y: auto;
		scrollbar-width: thin;
		scrollbar-color: var(--border-strong) transparent;
		border-block: var(--hairline) solid var(--border-subtle);
	}
	.lines:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.line {
		--word: var(--text-strong);
		--rest: var(--text-2);
		padding-block: var(--space-1);
	}
	.line + .line {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.line[data-over] {
		--word: var(--text-3);
		--rest: var(--text-3);
	}
	.line[data-given] {
		--word: var(--status-success-fg);
		--rest: var(--status-success-fg);
	}
	.line__say {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-2);
		color: var(--rest);
		font-family: var(--font-mono);
		font-size: var(--text-lg);
		font-variant-ligatures: none;
		line-height: 20px;
	}
	.line__words {
		min-width: 0;
	}
	.line__start {
		white-space: nowrap;
	}
	.line__words > strong {
		display: inline-block;
		max-width: 100%;
		color: var(--word);
		font-weight: var(--weight-medium);
		overflow-wrap: anywhere;
		vertical-align: top;
	}
	.line__mark {
		display: inline-flex;
		flex: 0 0 14px;
		align-items: center;
		height: 20px;
	}
	.line__means {
		color: var(--rest);
		font-size: var(--text-xs);
		line-height: 15px;
		overflow-wrap: anywhere;
	}
</style>
