<!--
@component
One message of the conversation with Wright. A reply names a cause with a bold title
(`**Cause: what went wrong.**`) and links the problem it is about; that title opens the cause. A
title whose problem the reply does not link stays plain bold text.
-->
<script module lang="ts">
	import type { MessageLink } from '$lib/api/wright';

	/** Text for the markdown renderer, or a line that opens with a cause's title. */
	type BodyPart =
		| { kind: 'text'; text: string }
		| { kind: 'cause'; title: string; rest: string; problemId: number };

	/** `**Cause: ...** what follows`. A title with a link of its own is left to the renderer. */
	const CAUSE_LINE = /^\*\*((?:root )?cause\b(?:[^*[]|\*(?!\*))*)\*\*(.*)$/i;
	const NAMED_PROBLEM = /(?:problem\s*#?|#)(\d+)/gi;

	/** The problem a title is about: the only one linked, or the last linked one named before it. */
	function problemOfTitle(links: MessageLink[], before: string): number | null {
		const linked = links.filter((link) => link.kind === 'problem').map((link) => link.id);
		if (linked.length === 1) return linked[0]!;
		const named = [...before.matchAll(NAMED_PROBLEM)].map((match) => Number(match[1]));
		return named.findLast((id) => linked.includes(id)) ?? null;
	}

	function bodyParts(body: string, links: MessageLink[]): BodyPart[] {
		const parts: BodyPart[] = [];
		const lines = body.split('\n');
		let text: string[] = [];
		let fenced = false;
		const flush = (): void => {
			if (text.some((line) => line.trim().length > 0)) {
				parts.push({ kind: 'text', text: text.join('\n') });
			}
			text = [];
		};
		lines.forEach((line, index) => {
			if (line.startsWith('```')) fenced = !fenced;
			const match = fenced ? null : CAUSE_LINE.exec(line);
			const before = lines.filter((_, at) => at < index).join('\n');
			const problemId = match === null ? null : problemOfTitle(links, before);
			if (match === null || problemId === null) {
				text.push(line);
				return;
			}
			flush();
			parts.push({ kind: 'cause', title: match[1]!, rest: match[2]!, problemId });
		});
		flush();
		return parts;
	}
</script>

<script lang="ts">
	import type { WrightMessage } from '$lib/api/wright';
	import InlineMarkdown from '$lib/components/shared/InlineMarkdown.svelte';
	import LinkChipRow, { type LinkChip } from '$lib/components/shared/LinkChipRow.svelte';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import CommsAvatar from '$lib/comms/CommsAvatar.svelte';
	import type { UndoStatus } from '$lib/wright/store.svelte';
	import { clockTime, messageLinks } from '$lib/wright/present';
	import { CircleAlert, FileSearch, Wrench } from '@lucide/svelte';
	import type { Component } from 'svelte';
	import WrightChangeCard from './WrightChangeCard.svelte';
	import type { UndoState } from './UndoSlot.svelte';

	interface Props {
		message: WrightMessage;
		undo: Record<string, UndoStatus>;
		/** Why steer Undo is off, such as an unpaired browser. */
		undoDisabledReason?: string | null;
		/** The id of the row that shows a problem's cause: `cause-18`, or the problem's own row. */
		causeRowId?: (problemId: number) => string;
		onUndoSteer: (message: WrightMessage) => void;
	}

	const {
		message,
		undo,
		undoDisabledReason = null,
		causeRowId = (problemId) => `problem-${problemId}`,
		onUndoSteer
	}: Props = $props();

	const parts = $derived(bodyParts(message.body, message.links));

	const wright = $derived(message.author === 'wright');
	const ICON: Record<string, Component> = { problem: CircleAlert, action: Wrench, fix: Wrench };
	const chips = $derived<LinkChip[]>(
		messageLinks(message).map((link) => ({
			icon: ICON[link.kind] ?? FileSearch,
			kind: link.text.split(' ')[0],
			text: link.text.split(' ').slice(1).join(' '),
			href: link.href
		}))
	);
	const steerUndo = $derived<UndoState>(
		message.steer === null
			? 'none'
			: message.steer.undone_at !== null
				? 'undone'
				: (undo[`steer-${message.steer.id}`]?.state ?? (message.steer.can_undo ? 'ready' : 'none'))
	);
</script>

<li class="msg" id="msg-{message.id}" data-from={message.author} data-slot="wright-message-row">
	<div class="msg__gutter">
		{#if wright}
			<CommsAvatar sessionUuid="wright" label="Wright" sender="mike" />
		{:else}
			<CommsAvatar sessionUuid="operator" label="You" sender="operator" />
		{/if}
	</div>
	<div class="msg__col">
		<div class="msg__head">
			<span class="msg__sender">{wright ? 'Wright' : 'You'}</span>
			<span class="msg__time">{clockTime(message.created_at)}</span>
		</div>
		<div class="msg__p">
			{#each parts as part, i (i)}
				{#if part.kind === 'text'}
					<MarkdownText text={part.text} />
				{:else}
					<!-- prettier-ignore -->
					<p class="msg__line"><strong><a class="msg__cause" href={`#${causeRowId(part.problemId)}`}><InlineMarkdown text={part.title} /></a></strong><InlineMarkdown text={part.rest} /></p>
				{/if}
			{/each}
		</div>
		{#if message.steer}
			<WrightChangeCard
				change={message.steer.change}
				undo={steerUndo}
				{undoDisabledReason}
				undoReason={undo[`steer-${message.steer.id}`]?.reason ?? null}
				onUndo={() => onUndoSteer(message)}
			/>
		{/if}
		<LinkChipRow items={chips} label="Evidence for this reply" />
	</div>
</li>

<style>
	.msg {
		display: flex;
		gap: var(--space-2);
		padding: var(--space-3) 0;
		border-top: var(--hairline) solid var(--border-subtle);
		scroll-margin-top: var(--space-6);
	}

	.msg:target {
		background: var(--surface-2);
	}

	.msg__gutter {
		flex: none;
		width: var(--control-h);
		padding-top: 2px;
	}

	.msg__col {
		flex: 1;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}

	.msg__head {
		display: flex;
		align-items: baseline;
		flex-wrap: wrap;
		gap: var(--space-1) var(--space-2);
	}

	.msg__sender {
		font-family: var(--font-display);
		font-size: var(--text-md);
		font-weight: 700;
		color: var(--text-strong);
	}

	.msg__time {
		font-family: var(--font-mono);
		font-size: var(--text-caption);
		color: var(--text-3);
	}

	.msg__p {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		margin: 0;
		max-width: 92ch;
		font-family: var(--font-mono);
		font-size: var(--text-sm);
		line-height: 1.5;
		color: var(--text-1);
		overflow-wrap: anywhere;
	}

	.msg__line {
		margin: 0;
		white-space: pre-wrap;
	}

	/* The link style MarkdownText gives the links around it. */
	.msg__cause {
		color: var(--interactive-active-fg);
		text-decoration: underline;
		text-underline-offset: 2px;
	}

	.msg__cause:hover {
		color: var(--text-strong);
	}

	.msg__cause:focus-visible {
		outline: none;
		box-shadow: 0 0 0 2px var(--interactive-focus-ring);
	}
</style>
