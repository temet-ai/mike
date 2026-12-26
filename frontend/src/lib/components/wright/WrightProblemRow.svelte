<script lang="ts">
	import { FileSearch, Link } from '@lucide/svelte';
	import type { Snippet } from 'svelte';
	import type { WrightProblem } from '$lib/api/wright';
	import Badge from '$lib/components/shared/Badge.svelte';
	import InlineMarkdown from '$lib/components/shared/InlineMarkdown.svelte';
	import LinkChipRow, { type LinkChip } from '$lib/components/shared/LinkChipRow.svelte';
	import {
		dayAndTime,
		dayAndTimeInline,
		evidenceFigures,
		problemLinks,
		problemTitle,
		resourceDisplay
	} from '$lib/wright/present';

	interface Props {
		problem: WrightProblem;
		/** The state the section is named for ("Open now"): its rows carry no badge for it. */
		unmarkedState?: 'open' | 'healthy' | null;
		/** When most rows of the list were last seen: the section's count says it, so a row names its own time only when it differs. */
		commonLastSeen?: string | null;
		/** The row sits under a heading that names its kind and the figures every row shares. */
		grouped?: boolean;
		/** The row sits under a cause of this one problem, whose row already says the resource: only the figures, dates and links show. */
		bare?: boolean;
		sharedFigures?: readonly string[];
		/** A link to this row (`#problem-id`) asks for its detail to be open. */
		requestOpen?: boolean;
		/** The link names the row itself, so the row is marked; false when it names a part of the detail. */
		requestMark?: boolean;
		/** Called the first time the detail opens, so the page can load it. */
		onOpen?: (id: number) => void;
		/** The detail: findings, repairs, actions, evidence and episodes. */
		children?: Snippet;
	}

	const {
		problem,
		unmarkedState = null,
		commonLastSeen = null,
		grouped = false,
		bare = false,
		sharedFigures = [],
		requestOpen = false,
		requestMark = true,
		onOpen,
		children
	}: Props = $props();

	let open = $state(false);

	$effect(() => {
		if (requestOpen) open = true;
	});

	let opened = false;
	$effect(() => {
		if (open && !opened) {
			opened = true;
			onOpen?.(problem.id);
		}
	});

	const healthy = $derived(problem.state === 'healthy');
	const lastSeen = $derived(dayAndTime(problem.last_seen_at));
	const shown = $derived(
		resourceDisplay(
			problem.statement,
			problem.resource,
			problem.check_name,
			problem.latest_evidence
		)
	);
	const figures = $derived(
		evidenceFigures(problem.latest_evidence).filter((figure) => !sharedFigures.includes(figure))
	);
	/** Four figures show; the rest are in the row's hover. */
	const shownFigures = $derived(figures.slice(0, 4));
	const hiddenFigures = $derived(figures.slice(4));
	const links = $derived<LinkChip[]>(
		problemLinks(problem).map((link) => ({
			icon: link.kind === 'problem' ? Link : FileSearch,
			kind: link.kind === 'problem' ? 'Problem' : undefined,
			text: link.kind === 'problem' ? link.text.replace(/^Problem /, '') : link.text,
			href: link.href,
			external: link.external
		}))
	);
</script>

<li
	class="problem"
	class:problem--requested={requestOpen && requestMark}
	id="problem-{problem.id}"
	data-slot="wright-problem-row"
>
	<button
		type="button"
		class="problem__toggle"
		aria-expanded={open}
		aria-controls="problem-{problem.id}-detail"
		onclick={() => (open = !open)}
	>
		<span
			class="problem__head"
			class:problem__head--bare={grouped && (healthy ? 'healthy' : 'open') === unmarkedState}
		>
			{#if !grouped}<span class="problem__title">{problemTitle(problem.check_name)}</span>{/if}
			{#if (healthy ? 'healthy' : 'open') !== unmarkedState}
				<span class="problem__badge">
					<Badge variant={healthy ? 'chip-active' : 'chip-warning'}>
						{healthy ? 'Healthy' : 'Open'}
					</Badge>
				</span>
			{/if}
		</span>
		{#if !bare || figures.length === 0}
			<span class="problem__resource" title={shown.title}>
				<InlineMarkdown text={shown.text} />
			</span>
		{/if}
		{#if figures.length > 0}<span
				class="problem__meta"
				title={hiddenFigures.length > 0 ? `Also: ${hiddenFigures.join(' · ')}` : undefined}
			>
				<InlineMarkdown text={shownFigures.join(' · ')} />
			</span>{/if}
	</button>
	<div class="problem__metaline">
		<span class="problem__meta">
			Opened {dayAndTimeInline(problem.opened_at)}
			{#if healthy && problem.healthy_at}· healthy {dayAndTimeInline(problem.healthy_at)}
			{:else if lastSeen !== commonLastSeen}· last seen {dayAndTimeInline(
					problem.last_seen_at
				)}{/if}
			· {problem.episodes}
			{problem.episodes === 1 ? 'episode' : 'episodes'}
		</span>
		<LinkChipRow items={links} label="Evidence for problem {problem.id}" />
	</div>
	{#if open}
		<div class="problem__detail" id="problem-{problem.id}-detail">
			{@render children?.()}
		</div>
	{/if}
</li>

<style>
	.problem {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		padding: var(--space-3) var(--space-2);
		scroll-margin-top: var(--space-6);
	}

	.problem:not(:first-child) {
		border-top: var(--hairline) solid var(--border-subtle);
	}

	.problem--requested {
		background: var(--surface-2);
	}

	.problem__toggle {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		min-width: 0;
		padding: 0;
		border: 0;
		background: transparent;
		color: inherit;
		font: inherit;
		text-align: left;
		cursor: pointer;
	}

	.problem__toggle:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}

	.problem__head {
		display: flex;
		align-items: flex-start;
		gap: var(--space-2);
	}

	.problem__head--bare {
		display: none;
	}

	.problem__title {
		flex: 1;
		min-width: 0;
		font-family: var(--font-mono);
		font-size: var(--text-sm);
		font-weight: 600;
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}

	.problem__badge {
		flex: none;
		order: 9;
		margin-left: auto;
	}

	.problem__resource {
		font-family: var(--font-mono);
		font-size: var(--text-sm);
		line-height: 1.5;
		color: var(--text-1);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
		min-width: 0;
	}

	.problem__meta {
		font-family: var(--font-mono);
		font-size: var(--text-caption);
		color: var(--text-3);
	}

	.problem__metaline {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		column-gap: var(--space-3);
		row-gap: var(--space-1);
	}

	.problem__detail {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding-top: var(--space-2);
	}
</style>
