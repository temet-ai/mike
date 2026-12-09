<script lang="ts">
	import { formatClockLabel } from '$lib/time';
	import { getContext, untrack } from 'svelte';
	import {
		MessageSquare,
		Bot,
		Bell,
		CornerDownRight,
		Brain,
		Wrench,
		Workflow
	} from '@lucide/svelte';
	import type { OperatorTurnDto, ToolUseDto } from '$lib/types';
	import { cn } from '$lib/utils';
	import { COLLAPSE_STORE_KEY } from '$lib/context-keys';
	import type { CollapseStore } from '$lib/stores/collapseState.svelte';
	import { getResponseBody } from '$lib/api';
	import { walkResponseContent } from '$lib/components/message-view/messageWalker';
	import { replyView } from './turnReply';
	import ToolCallCard from '$lib/components/tool-calls/ToolCallCard.svelte';
	import WorkflowRunBand from './WorkflowRunBand.svelte';
	import GoldLabelControl from '$lib/components/eval/GoldLabelControl.svelte';
	import { Button } from '$lib/components/ui/button';
	import Badge from '$lib/components/shared/Badge.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import { plainPreview } from '$lib/markdown/simpleMarkdown';
	import PromptKindBadge from '$lib/components/shared/PromptKindBadge.svelte';
	import { KIND_LABEL, isKnownKind } from '$lib/components/shared/promptKind';
	import TurnVerdictChips from './TurnVerdictChips.svelte';
	import {
		parseIncomingMessages,
		parseTeammateMessages,
		teammateMessagePreview
	} from './teammateMessage';
	import { disclose } from '$lib/components/ui/motion';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import {
		categoryLabel,
		categoryColorVar,
		outcomeColorVar,
		outcomeLabel,
		formatTokenCount,
		filesTouchedOf,
		computeTurnToolStats,
		toolCallMatchesQuery,
		splitFirstLine,
		highlightSegments,
		turnCollapseKey,
		ledgerCellState,
		type AgentCallGroup,
		type ToolCategory
	} from './timelineTurnView';
	import { agentsRunningLabel } from '$lib/session-flow/sessionRunState';

	interface Props {
		turn: OperatorTurnDto;
		/** The operator turn's number; null for a turn another session started, which is not numbered. */
		index: number | null;
		/** The session's own calls in this turn. */
		toolCalls: ToolUseDto[];
		/** The calls of each agent this turn dispatched, listed under its Agent call. */
		agentCalls?: AgentCallGroup[];
		ledgerLoaded?: boolean;
		ledgerUnavailable: boolean;
		live: boolean;
		/** The request was still marked in flight, but the session has been quiet for a long time. */
		stalled?: boolean;
		/** Agents this turn dispatched that are running now. */
		agentsRunning?: number;
		now: number;
		defaultExpanded: boolean;
		query: string;
		toolFilter: string;
		forcedOpen: boolean | null;
		flash: boolean;
		jumpTargetRequestId: number | null;
		requestNumberFor: (id: number) => number | null;
		requestRange?: { first: number | null; last: number | null };
		statusFor: (id: number) => string;
		onManualToggle: () => void;
		onOpenDrawer: (id: number, kind: 'request' | 'response') => void;
		onJumpSelf: () => void;
	}

	let {
		turn,
		index,
		toolCalls,
		agentCalls = [],
		ledgerLoaded = true,
		ledgerUnavailable,
		live,
		stalled = false,
		agentsRunning = 0,
		now,
		defaultExpanded,
		query,
		toolFilter,
		forcedOpen,
		flash,
		jumpTargetRequestId,
		requestNumberFor,
		requestRange,
		statusFor,
		onManualToggle,
		onOpenDrawer,
		onJumpSelf
	}: Props = $props();

	const collapseStore = getContext<CollapseStore | undefined>(COLLAPSE_STORE_KEY);
	const collapseKey = $derived(turnCollapseKey(turn));
	let localOpen = $state(untrack(() => defaultExpanded));

	const ownOpen = $derived(collapseStore ? !collapseStore.isCollapsed(collapseKey) : localOpen);
	const open = $derived(forcedOpen ?? ownOpen);

	function toggle(): void {
		onManualToggle();
		if (collapseStore) {
			collapseStore.toggle(collapseKey);
		} else {
			localOpen = !localOpen;
		}
	}

	const reqRange = $derived.by(() => {
		const s = requestRange?.first ?? turn.start_request_number;
		const e = requestRange?.last ?? turn.end_request_number;
		return s === e ? `#${s}` : `#${s}–#${e}`;
	});

	const outcome = $derived(turn.outcome);
	// The outcome word is left out while the turn is in review, and when the reaction chip says the same word.
	const showOutcome = $derived(
		live ||
			stalled ||
			agentsRunning > 0 ||
			(outcome !== 'unknown' && outcome !== '' && turn.reaction?.replaceAll('_', ' ') !== outcome)
	);
	const accentVar = $derived(
		agentsRunning > 0 && !live && !stalled ? '--signal-active' : outcomeColorVar(outcome, live)
	);
	/** The one status word: the turn's own request in flight, and its agents running. */
	const statusWord = $derived.by(() => {
		if (stalled) return 'no response recorded';
		const own = live ? 'in flight' : null;
		const agents = agentsRunning > 0 ? agentsRunningLabel(agentsRunning) : null;
		if (own !== null || agents !== null) return [own, agents].filter((p) => p !== null).join(' · ');
		return outcomeLabel(outcome, false);
	});
	const totalTokens = $derived(
		formatTokenCount(turn.total_input_tokens) +
			'↓ ' +
			formatTokenCount(turn.total_output_tokens) +
			'↑'
	);
	const whenLabel = $derived(formatClockLabel(turn.created_at, now));

	const displayPrompt = $derived(
		turn.user_prompt
			.replace(/<system-reminder(?:\s[^>]*)?>[\s\S]*?<\/system-reminder>/g, '')
			.replace(
				/<[a-z][a-z0-9-]*(?::[a-z][a-z0-9-]*)?>[\s\S]*?<\/[a-z][a-z0-9-]*(?::[a-z][a-z0-9-]*)?>|<[a-z][a-z0-9-]*(?::[a-z][a-z0-9-]*)?\s*\/>/g,
				''
			)
			.trim()
	);
	const promptPreview = $derived(splitFirstLine(displayPrompt));

	const teammateMessages = $derived(
		turn.prompt_kind === 'teammate-message' ? parseTeammateMessages(turn.user_prompt) : []
	);
	const isTeammateMessage = $derived(teammateMessages.length > 0);
	const headerPreviewText = $derived(
		plainPreview(isTeammateMessage ? teammateMessagePreview(teammateMessages) : promptPreview.first)
	);
	/** A turn another session started is titled by who sent the message. */
	const senderTitle = $derived.by((): string | null => {
		if (turn.prompt_kind !== 'teammate-message') return null;
		const senders = [...new Set(parseIncomingMessages(turn.user_prompt).map((m) => m.from))];
		return senders.length > 0 ? `From ${senders.join(', ')}` : null;
	});
	/** A turn with no operator text is titled by what authored it, so the kind is not shown a second time as a tag. */
	const kindTitle = $derived.by((): string | null => {
		if (senderTitle !== null) return senderTitle;
		const kind = turn.prompt_kind;
		if (kind == null || kind === 'operator') return null;
		const label = isKnownKind(kind) ? KIND_LABEL[kind] : kind;
		const lower = label.toLowerCase();
		return lower.charAt(0).toUpperCase() + lower.slice(1);
	});

	const reply = $derived(replyView(turn));
	/** Newlines become spaces so the two-line clamp shows text, not a lone ellipsis on a third line. */
	const replyPreviewText = $derived(plainPreview(reply.text));
	/** A turn authored by the harness gets one header line: its reply is the title. */
	const compact = $derived(kindTitle !== null);

	const stats = $derived(computeTurnToolStats(toolCalls));
	const agentCallCount = $derived(agentCalls.reduce((n, group) => n + group.calls.length, 0));
	const ledgerState = $derived(
		ledgerCellState(ledgerUnavailable, ledgerLoaded, toolCalls.length + agentCallCount)
	);
	const catChips = $derived.by(() => {
		const cats: ToolCategory[] = ['read', 'edit', 'exec', 'dispatch'];
		return cats
			.filter((c) => stats.catCounts[c] > 0)
			.map((c) => ({
				cat: c,
				label: categoryLabel(c),
				count: stats.catCounts[c],
				colorVar: categoryColorVar(c)
			}));
	});
	const fileCount = $derived(filesTouchedOf(turn).length);
	const plural = (n: number, word: string): string => `${n} ${word}${n === 1 ? '' : 's'}`;
	// Counted from the calls listed: the session's own, and those of the agents this turn dispatched.
	const toolSummary = $derived.by(() => {
		if (ledgerState === 'pending' || ledgerState === 'unavailable') return '';
		const here = toolCalls.length;
		const head =
			agentCallCount > 0
				? `${plural(here, 'tool call')} here · ${agentCallCount} in its agents`
				: plural(here, 'tool call');
		return head + (fileCount > 0 ? ` · ${plural(fileCount, 'file')} changed` : '');
	});

	/** Agents whose Agent call is listed get their calls under that row; the rest follow the list. */
	const agentGroupByToolId = $derived(
		new Map(
			agentCalls
				.filter((group) => group.dispatchToolId !== null)
				.map((group) => [group.dispatchToolId!, group])
		)
	);
	const trailingAgentGroups = $derived(
		agentCalls.filter(
			(group) =>
				group.dispatchToolId === null ||
				!visibleCalls.some((t) => t.tool_id === group.dispatchToolId)
		)
	);
	const agentCallsKey = (group: AgentCallGroup): string =>
		`turn-agent-calls:${turn.session_id}:${group.key}`;
	let localAgentOpen = $state<Record<string, boolean>>({});
	function agentGroupOpen(group: AgentCallGroup): boolean {
		const key = agentCallsKey(group);
		return collapseStore ? collapseStore.isExpanded(key, false) : (localAgentOpen[key] ?? false);
	}
	function toggleAgentGroup(group: AgentCallGroup): void {
		const key = agentCallsKey(group);
		if (collapseStore) collapseStore.toggle(key);
		else localAgentOpen = { ...localAgentOpen, [key]: !(localAgentOpen[key] ?? false) };
	}

	let showAllTools = $state(false);
	const SHOWN_CAP = 24;
	const jumpTargetInThisTurn = $derived(
		jumpTargetRequestId !== null && toolCalls.some((t) => t.request_id === jumpTargetRequestId)
	);
	$effect(() => {
		if (jumpTargetInThisTurn) showAllTools = true;
	});
	const visibleCalls = $derived(showAllTools ? toolCalls : toolCalls.slice(0, SHOWN_CAP));
	const hasMoreTools = $derived(toolCalls.length > visibleCalls.length);
	const maxBytes = $derived(Math.max(1, ...toolCalls.map((t) => t.result?.content_bytes ?? 0)));

	const workflowRequestIds = $derived.by(() => {
		return Array.from(
			new Set(toolCalls.filter((t) => t.tool_name === 'Workflow').map((t) => t.request_id))
		);
	});

	type ReasoningState =
		| { kind: 'idle' }
		| { kind: 'loading' }
		| { kind: 'ready'; text: string }
		| { kind: 'none' }
		| { kind: 'error' };
	let reasoningState = $state<ReasoningState>({ kind: 'idle' });
	let reasoningOpen = $state(false);

	$effect(() => {
		if (!open || live) return;
		untrack(() => {
			if (reasoningState.kind !== 'idle') return;
			reasoningState = { kind: 'loading' };
			void getResponseBody(turn.end_request_id)
				.then((payload) => {
					if (!payload.text) {
						reasoningState = { kind: 'none' };
						return;
					}
					let parsed: unknown;
					try {
						parsed = JSON.parse(payload.text);
					} catch {
						reasoningState = { kind: 'none' };
						return;
					}
					const msg = walkResponseContent(parsed, 0);
					const thinking = (msg?.blocks ?? [])
						.filter((b): b is { kind: 'thinking'; text: string } => b.kind === 'thinking')
						.map((b) => b.text)
						.join('\n\n');
					reasoningState =
						thinking.trim().length > 0 ? { kind: 'ready', text: thinking } : { kind: 'none' };
				})
				.catch(() => {
					reasoningState = { kind: 'error' };
				});
		});
	});
</script>

{#snippet toolRow(tool: ToolUseDto)}
	{@const status = statusFor(tool.request_id)}
	{@const running = !tool.result && (status === 'Pending' || status === 'Streaming')}
	{@const dim =
		(toolFilter !== 'all' && tool.tool_name !== toolFilter) ||
		(query.length > 0 && !toolCallMatchesQuery(tool, query))}
	<ToolCallCard
		{tool}
		requestNumber={requestNumberFor(tool.request_id)}
		{maxBytes}
		{running}
		{dim}
		forceOpen={tool.request_id === jumpTargetRequestId}
		onOpenDrawer={(kind) => onOpenDrawer(tool.request_id, kind)}
	/>
{/snippet}

{#snippet agentGroupBlock(group: AgentCallGroup)}
	{@const groupOpen = agentGroupOpen(group)}
	<div class="tc-agent-calls" data-slot="agent-calls">
		<button
			type="button"
			class="tc-agent-calls__head"
			aria-expanded={groupOpen}
			aria-label={`${groupOpen ? 'Hide' : 'Show'} the ${group.calls.length} tool calls of ${group.label}`}
			onclick={() => toggleAgentGroup(group)}
		>
			<Bot size={11} class="shrink-0 text-[var(--text-3)]" aria-hidden="true" />
			<span class="text-label text-[var(--text-2)]">{group.label}</span>
			<span class="font-mono text-micro tabular-nums text-[var(--text-faint)]">
				{plural(group.calls.length, 'tool call')}
			</span>
		</button>
		{#if groupOpen}
			<div class="tc-agent-calls__list" transition:disclose>
				{#each group.calls as tool (tool.tool_id)}
					{@render toolRow(tool)}
				{/each}
			</div>
		{/if}
	</div>
{/snippet}

<div
	class="tc-elev group/tc @container/tc"
	data-elevation="card"
	data-elevation-raise
	data-motion="hover"
>
	<article
		class={cn('tc', flash && 'tc--flash')}
		style="--tc-accent: var({accentVar});"
		data-slot="turn-card"
		data-band-id={turn.start_request_id}
		data-turn-id={turn.turn_id}
		data-outcome={outcome}
		data-augmented-ui="tl-clip br-clip border"
	>
		<header class={cn('tc-header', compact && 'tc-header--compact')}>
			<button
				type="button"
				class="group flex min-w-0 items-center gap-2.5 px-3 py-2 text-left"
				class:flex-1={compact}
				class:w-full={!compact}
				data-elevation-trigger
				data-motion="hover"
				aria-expanded={open}
				aria-label={index === null
					? `${open ? 'Collapse' : 'Expand'} ${kindTitle ?? 'turn'}`
					: `${open ? 'Collapse' : 'Expand'} operator turn ${index}`}
				onclick={toggle}
			>
				<DisclosureMarker {open} size={14} class="shrink-0" />
				{#if index !== null}
					<span
						class="font-display shrink-0 rounded-[2px] px-1.5 py-0.5 text-xs font-bold"
						style="color: var(--tc-accent); background: color-mix(in srgb, var(--tc-accent) 12%, transparent); border: 1px solid color-mix(in srgb, var(--tc-accent) 30%, transparent);"
					>
						{String(index).padStart(2, '0')}
					</span>
				{/if}
				{#if compact && senderTitle !== null}
					<Bot size={12} class="shrink-0 text-[var(--data-teal-fg)]" aria-hidden="true" />
					<span class="shrink-0 text-xs font-semibold text-[var(--text-2)]">{senderTitle}</span>
					<span class="tc-compact-title min-w-0 flex-1 text-xs text-[var(--text-1)]">
						{replyPreviewText}
					</span>
				{:else if compact}
					<Tooltip text={kindTitle ?? ''}>
						{#snippet child({ props })}
							<span {...props} class="inline-flex shrink-0" role="img" aria-label={kindTitle}>
								<Bell size={12} class="text-[var(--text-3)]" aria-hidden="true" />
							</span>
						{/snippet}
					</Tooltip>
					<span class="tc-compact-title min-w-0 flex-1 text-xs text-[var(--text-3)]">
						{replyPreviewText.length > 0 ? replyPreviewText : (kindTitle ?? '')}
					</span>
				{:else}
					{#if isTeammateMessage}
						<Bot size={12} class="shrink-0 text-[var(--data-teal-fg)]" aria-hidden="true" />
					{:else}
						<MessageSquare
							size={12}
							class="shrink-0 text-[var(--data-teal-fg)]"
							aria-hidden="true"
						/>
					{/if}
					<span class="tc-prompt-preview min-w-0 flex-1 text-xs text-[var(--text-1)]">
						{#if headerPreviewText.trim().length === 0}
							<span class="font-mono text-xs text-[var(--text-3)]">
								{kindTitle ?? 'continuation — no operator message'}
							</span>
						{:else}
							{#each highlightSegments(headerPreviewText, query) as seg, i (i)}
								{#if seg.mark}<mark
										class="bg-[var(--interactive-active-bg)] text-[var(--interactive-active-fg)]"
									>
										{seg.text}
									</mark>{:else}{seg.text}{/if}
							{/each}
						{/if}
					</span>
				{/if}
			</button>
			<div
				class={cn(
					'flex flex-wrap items-center gap-2 px-3',
					compact ? 'shrink-0 py-2' : 'pb-2 pl-9'
				)}
			>
				<button
					type="button"
					class="whitespace-nowrap rounded-[2px] border border-[var(--border-subtle)] bg-[var(--surface-bg)] px-1.5 py-0.5 font-mono text-micro tabular-nums text-[var(--text-3)] hover:border-[var(--interactive-active-border)] hover:text-[var(--interactive-active-fg)]"
					title={`Requests ${reqRange}`}
					onclick={onJumpSelf}
				>
					{reqRange}
				</button>
				{#if !compact}<PromptKindBadge kind={turn.prompt_kind} />{/if}
				{#each catChips as chip (chip.cat)}
					<span
						class="inline-flex items-center gap-1 font-mono text-micro tabular-nums text-[var(--text-3)]"
					>
						<span
							class="size-[7px] rounded-[2px]"
							style="background: var({chip.colorVar});"
							aria-hidden="true"
						></span>
						{chip.count}
						{chip.label}
					</span>
				{/each}
				{#if stats.errorCount > 0}
					<span
						class="inline-flex items-center gap-1 font-mono text-micro tabular-nums text-[var(--status-danger-fg)]"
					>
						{stats.errorCount} err
					</span>
				{/if}
				<div class={cn('flex flex-wrap items-center justify-end gap-2.5', !compact && 'ml-auto')}>
					<span class="font-mono text-micro tabular-nums text-[var(--text-faint)]">
						{whenLabel}
					</span>
					<span class="font-mono text-micro tabular-nums text-[var(--text-3)]">{totalTokens}</span>
					{#if showOutcome}
						<span
							class="inline-flex items-center gap-1.5 text-micro font-semibold uppercase tracking-wider"
							style="color: var(--tc-accent);"
						>
							{statusWord}
						</span>
					{/if}
					<TurnVerdictChips {turn} />
					<Button
						variant="outline"
						size="sm"
						class={cn(
							'invisible group-hover/tc:visible group-focus-within/tc:visible @max-xl/tc:hidden',
							open && 'visible @max-xl/tc:inline-flex'
						)}
						onclick={() => onOpenDrawer(turn.start_request_id, 'request')}
					>
						view request
					</Button>
				</div>
			</div>
		</header>

		{#if open}
			<div class="tc-body" transition:disclose>
				<div class="tc-body__inner">
					{#if reasoningState.kind === 'ready'}
						<button
							type="button"
							class="flex w-full items-center gap-2 border-b border-[var(--border-subtle)] bg-[var(--surface-bg)] px-3.5 py-1.5 pl-9 @max-xl/tc:pl-3.5 text-left text-[var(--text-3)] hover:text-[var(--text-strong)]"
							aria-expanded={reasoningOpen}
							onclick={() => (reasoningOpen = !reasoningOpen)}
						>
							<DisclosureMarker open={reasoningOpen} size={11} />
							<Brain size={11} class="text-[var(--status-steering-fg)]" aria-hidden="true" />
							<span class="text-label tracking-wide">Reasoning</span>
							<span class="text-micro text-[var(--text-faint)]">
								{reasoningState.text.length} chars
							</span>
						</button>
						{#if reasoningOpen}
							<div
								class="border-b border-[var(--border-subtle)] bg-[var(--surface-bg)] px-3.5 py-2.5 pl-[52px] @max-xl/tc:pl-3.5"
							>
								<p
									class="m-0 whitespace-pre-wrap text-label italic leading-relaxed text-[var(--text-3)]"
								>
									{reasoningState.text}
								</p>
							</div>
						{/if}
					{/if}

					{#if ledgerState !== 'empty'}
						<div
							class="border-b border-[var(--border-subtle)] bg-[var(--surface-bg)] px-3.5 py-2.5 pl-9 @max-xl/tc:pl-3.5"
						>
							<div class="mb-2 flex items-center gap-1.5">
								<Wrench size={11} class="text-[var(--text-3)]" aria-hidden="true" />
								<span
									class="text-micro font-semibold uppercase tracking-wider text-[var(--text-3)]"
								>
									Tools
								</span>
								{#if toolSummary}
									<span class="text-micro text-[var(--text-faint)]">{toolSummary}</span>
								{/if}
							</div>
							{#if ledgerState === 'unavailable'}
								<p class="m-0 text-label italic text-[var(--text-faint)]">
									Tool calls unavailable — the session ledger failed to load.
								</p>
							{:else if ledgerState === 'pending'}
								<p class="m-0 text-label italic text-[var(--text-faint)]">Loading tool calls…</p>
							{:else}
								<div class="flex flex-col">
									{#each visibleCalls as tool (tool.tool_id)}
										{@const group = agentGroupByToolId.get(tool.tool_id)}
										{@render toolRow(tool)}
										{#if group}{@render agentGroupBlock(group)}{/if}
									{/each}
									{#each trailingAgentGroups as group (group.key)}
										{@render agentGroupBlock(group)}
									{/each}
								</div>
								{#if hasMoreTools}
									<span class="mt-2 inline-flex bg-[var(--surface-bg)]">
										<button
											type="button"
											class="tc-showall inline-flex items-center gap-1.5 px-2.5 py-1 text-label text-[var(--text-2)] hover:text-[var(--interactive-active-fg)]"
											data-augmented-ui="tr-clip bl-clip border"
											onclick={() => (showAllTools = true)}
										>
											<DisclosureMarker open={false} size={12} />
											Show all {toolCalls.length} tool calls
										</button>
									</span>
								{/if}
							{/if}
						</div>
					{/if}

					{#if workflowRequestIds.length > 0}
						<div
							class="border-b border-[var(--border-subtle)] bg-[var(--surface-bg)] px-3.5 py-2.5 pl-9 @max-xl/tc:pl-3.5"
						>
							<div class="mb-2 flex items-center gap-1.5">
								<Workflow size={11} class="text-[var(--text-3)]" aria-hidden="true" />
								<span
									class="text-micro font-semibold uppercase tracking-wider text-[var(--text-3)]"
								>
									Workflow runs
								</span>
							</div>
							<div class="flex flex-col">
								{#each workflowRequestIds as reqId (reqId)}
									<WorkflowRunBand sessionId={turn.session_id} parentRequestId={reqId} {now} />
								{/each}
							</div>
						</div>
					{/if}

					<div class="px-3.5 py-2.5 pl-9 @max-xl/tc:pl-3.5">
						<div
							class="mb-2 flex items-center gap-1.5 text-micro font-semibold uppercase tracking-wider"
						>
							<CornerDownRight size={11} class="text-[var(--tc-accent)]" aria-hidden="true" />
							<span style="color: var(--tc-accent);">{live ? 'Latest output' : 'Reply'}</span>
							<Button
								variant="outline"
								size="sm"
								class="ml-auto"
								onclick={() =>
									onOpenDrawer(turn.stop_request_id ?? turn.end_request_id, 'response')}
							>
								view response
							</Button>
						</div>
						{#if reply.show}
							<div class="tc-reply text-[var(--text-1)]">
								{#if query.length === 0}
									<MarkdownText text={reply.text} />
								{:else}
									<p class="m-0 whitespace-pre-wrap break-words">
										{#each highlightSegments(reply.text, query) as seg, i (i)}
											{#if seg.mark}<mark
													class="bg-[var(--interactive-active-bg)] text-[var(--interactive-active-fg)]"
												>
													{seg.text}
												</mark>{:else}{seg.text}{/if}
										{/each}
									</p>
								{/if}
								{#if reply.interrupted}
									<Badge variant="chip-error" class="mt-2">interrupted</Badge>
								{/if}
							</div>
						{:else}
							<p class="m-0 text-label italic text-[var(--text-faint)]">No reply captured yet.</p>
						{/if}
					</div>

					<div class="border-t border-[var(--border-subtle)] px-3.5 py-2.5 pl-9 @max-xl/tc:pl-3.5">
						<GoldLabelControl
							subject={{ kind: 'turn', turnId: turn.turn_id }}
							sessionId={turn.session_id}
							axes={['reaction', 'delivery']}
							context="turn_card"
						/>
					</div>
				</div>
			</div>
		{:else if !compact}
			<button
				type="button"
				class="flex w-full items-start gap-2 border-t border-[var(--border-subtle)] px-3.5 py-2 pl-9 @max-xl/tc:pl-3.5 text-left hover:bg-[var(--surface-2)]"
				aria-label={index === null
					? `Expand ${kindTitle ?? 'turn'} (reply preview)`
					: `Expand operator turn ${index} (reply preview)`}
				onclick={toggle}
			>
				<CornerDownRight
					size={11}
					class="mt-0.5 shrink-0 text-[var(--tc-accent)]"
					aria-hidden="true"
				/>
				<p class="tc-reply-preview m-0 text-label leading-normal text-[var(--text-3)]">
					{replyPreviewText.length > 0 ? replyPreviewText : '(no reply yet)'}
				</p>
			</button>
		{/if}
	</article>
</div>

<style>
	.tc-agent-calls {
		margin: 2px 0 6px 22px;
	}
	.tc-agent-calls__head {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		padding: 3px 0;
		text-align: left;
		cursor: pointer;
	}
	.tc-agent-calls__head:hover span:first-of-type {
		color: var(--interactive-active-fg);
	}
	.tc-agent-calls__head:focus-visible {
		outline: 1px solid var(--interactive-active-border);
		outline-offset: 2px;
	}
	.tc-agent-calls__list {
		display: flex;
		flex-direction: column;
	}
	.tc {
		position: relative;
		--edge: 8px;
		--aug-tl: var(--edge);
		--aug-br: var(--edge);
		--aug-border-all: 1px;
		--aug-border-bg: var(--tc-accent);
		background: var(--surface-card);
		overflow: clip;
		box-shadow: inset 0 1px 0 var(--surface-shine);
	}

	.tc-body {
		display: grid;
	}
	.tc-body__inner {
		min-height: 0;
		overflow: hidden;
	}
	.tc-header {
		position: sticky;
		top: calc(44px + var(--timeline-cmdbar-h, 0px));
		z-index: 10;
		background: var(--surface-card);
		border-bottom: 1px solid var(--border-subtle);
	}
	@media (max-width: 37.499rem) {
		.tc-header {
			position: static;
		}
	}
	.tc::after {
		z-index: 11;
		pointer-events: none;
	}
	.tc-prompt-preview {
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.tc-reply-preview,
	.tc-compact-title {
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		overflow: hidden;
	}
	.tc-header--compact {
		display: flex;
		align-items: center;
	}
	.tc-reply {
		max-width: 92ch;
		font-size: var(--text-sm);
		line-height: 1.6;
		overflow-wrap: anywhere;
	}
	.tc-showall {
		--edge: 5px;
		--aug-tr: var(--edge);
		--aug-bl: var(--edge);
		--aug-border-all: 1px;
		--aug-border-bg: var(--border-subtle);
	}
	.tc-showall:hover {
		--aug-border-bg: var(--interactive-active-border);
	}
	.tc--flash {
		animation: tc-flash-fade var(--dur-3) var(--ease-io) both;
	}
	@keyframes tc-flash-fade {
		0% {
			background: color-mix(in srgb, var(--tc-accent) 16%, transparent);
		}
		100% {
			background: transparent;
		}
	}
</style>
