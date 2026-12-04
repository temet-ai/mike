<script lang="ts">
	import { resolve } from '$app/paths';
	import type { ResolvedPathname } from '$app/types';
	import type { CacheBreak } from '$lib/api/cacheBreaks';
	import { sessionDisplayName } from '$lib/sessionName';
	import { getContext } from 'svelte';
	import { SESSION_LIST_STORE_KEY } from '$lib/context-keys';
	import type { SessionListStore } from '$lib/stores/sessions.svelte';
	import { formatClockLabel } from '$lib/time';
	import { Root as DataTable, Row, Cell } from '$lib/components/ui/data-table';
	import type { DataTableColumn } from '$lib/components/ui/data-table';
	import {
		COLUMN_TOOLTIPS,
		causeLabel,
		detailNoteParts,
		formatGap,
		formatTokens,
		locationLabel
	} from './cacheBreakFormat';

	interface Props {
		breaks: CacheBreak[];
		now: number;
		showSession?: boolean;
		label?: string;
		/** Show the Kind column; by default only when the rows differ in kind. */
		showKind?: boolean;
	}

	let { breaks, now, showSession = false, label = 'Cache breaks', showKind }: Props = $props();

	const sessionStore = getContext<SessionListStore | undefined>(SESSION_LIST_STORE_KEY);

	/** The title, else the folder of the session's cwd (from the break row, else the session list), else the short id. */
	function sessionName(item: CacheBreak): string {
		const known = sessionStore?.searchSessionById(item.session_id) ?? null;
		return sessionDisplayName({
			id: item.session_id,
			title: item.session_title ?? known?.title ?? null,
			cwd: item.session_cwd ?? known?.cwd ?? null,
			project: item.session_project ?? known?.project ?? null
		});
	}

	const kindColumn = $derived(showKind ?? new Set(breaks.map((b) => b.kind)).size > 1);

	const columns = $derived<DataTableColumn[]>([
		{ key: 'when', label: 'When' },
		...(showSession ? [{ key: 'session', label: 'Session' }] : []),
		...(kindColumn ? [{ key: 'kind', label: 'Kind', tooltip: COLUMN_TOOLTIPS.kind }] : []),
		{ key: 'cause', label: 'Cause', tooltip: COLUMN_TOOLTIPS.cause },
		{ key: 'where', label: 'Where', tooltip: COLUMN_TOOLTIPS.where },
		{ key: 'tokens', label: 'Tokens rewritten', align: 'end', tooltip: COLUMN_TOOLTIPS.tokens },
		{ key: 'gap', label: 'Gap', align: 'end', tooltip: COLUMN_TOOLTIPS.gap },
		{ key: 'requests', label: 'Requests' }
	]);

	function requestHref(sessionId: string, requestId: number): ResolvedPathname {
		return resolve(
			`sessions/${encodeURIComponent(sessionId)}/requests/${requestId}` as `sessions/${string}/requests/${string}`
		);
	}

	function sessionHref(sessionId: string): ResolvedPathname {
		return resolve(`sessions/${encodeURIComponent(sessionId)}` as `sessions/${string}`);
	}
</script>

<DataTable {label} {columns} class="cbt">
	<tbody>
		{#each breaks as item (item.id)}
			{@const notes = detailNoteParts(item.detail)}
			<Row data-break-id={item.id}>
				<Cell mono data-label="When">
					<time datetime={item.occurred_at} title={item.occurred_at}>
						{formatClockLabel(item.occurred_at, now)}
					</time>
				</Cell>
				{#if showSession}
					<Cell data-label="Session">
						<a
							class="cbt-link cbt-session"
							href={sessionHref(item.session_id)}
							title={sessionName(item)}
						>
							{sessionName(item)}
						</a>
					</Cell>
				{/if}
				{#if kindColumn}
					<Cell mono data-label="Kind">{item.kind}</Cell>
				{/if}
				<Cell data-label="Cause">
					<span class="cbt-cause">
						<span class="cbt-mono">{causeLabel(item)}</span>
						{#each notes as note (note.lead)}
							<span class="cbt-note">
								{note.lead}{#each note.items as name, i (name)}{i === 0 ? ' ' : ' '}<span
										class="cbt-name"
									>
										{name}
									</span>{i < note.items.length - 1 ? ',' : ''}{/each}
							</span>
						{/each}
					</span>
				</Cell>
				<Cell mono data-label="Where">{locationLabel(item.location)}</Cell>
				<Cell align="end" mono data-label="Tokens rewritten">
					{formatTokens(item.tokens_rewritten)}
				</Cell>
				<Cell align="end" mono data-label="Gap">{formatGap(item.gap_seconds)}</Cell>
				<Cell mono data-label="Requests">
					<span class="cbt-requests">
						<a class="cbt-link" href={requestHref(item.session_id, item.request_id)}>
							request #{item.request_id}
						</a>
						{#if item.source_request_id !== null}
							<a class="cbt-link" href={requestHref(item.session_id, item.source_request_id)}>
								source #{item.source_request_id}
							</a>
						{/if}
					</span>
				</Cell>
			</Row>
		{/each}
	</tbody>
</DataTable>

<style>
	/* Beside a narrow card each break is four lines: when · kind · where, the cause, the numbers, the links.
	   It follows the card's width, not the window's. */
	:global(.cbt) {
		container-type: inline-size;
	}
	@container (max-width: 40rem) {
		:global(.cbt .dt thead) {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
		:global(.cbt .dt),
		:global(.cbt .dt tbody) {
			display: block;
		}
		:global(.cbt .dt-row) {
			display: flex;
			flex-wrap: wrap;
			column-gap: var(--space-2);
			padding: var(--space-2) var(--space-3);
			border-bottom: var(--hairline) solid var(--border-default);
		}
		:global(.cbt .dt-cell) {
			display: block;
			padding: 0;
			border-bottom: 0;
			text-align: left;
		}
		:global(.cbt .dt-cell[data-label='When']),
		:global(.cbt .dt-cell[data-label='Session']) {
			order: 1;
		}
		:global(.cbt .dt-cell[data-label='Kind']) {
			order: 2;
		}
		:global(.cbt .dt-cell[data-label='Where']) {
			order: 3;
		}
		:global(.cbt .dt-cell[data-label='Cause']) {
			order: 4;
			flex: 1 0 100%;
		}
		:global(.cbt .dt-cell[data-label='Tokens rewritten']) {
			order: 5;
		}
		:global(.cbt .dt-cell[data-label='Gap']) {
			order: 6;
		}
		:global(.cbt .dt-cell[data-label='Requests']) {
			order: 7;
			flex: 1 0 100%;
		}
		:global(.cbt .dt-cell[data-label='Kind'])::before,
		:global(.cbt .dt-cell[data-label='Where'])::before,
		:global(.cbt .dt-cell[data-label='Gap'])::before {
			content: '\00b7\00a0';
			color: var(--text-3);
		}
		:global(.cbt .dt-cell[data-label='Gap'])::before {
			content: '\00b7\00a0gap\00a0';
		}
		:global(.cbt .dt-cell[data-label='Tokens rewritten'])::after {
			content: '\00a0tokens';
			color: var(--text-3);
		}
		:global(.cbt .dt-cell[data-label='Requests']) .cbt-requests {
			flex-direction: row;
			flex-wrap: wrap;
			column-gap: var(--space-3);
		}
	}
	.cbt-cause,
	.cbt-requests {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
	}
	.cbt-mono {
		font-family: var(--font-mono, monospace);
		white-space: nowrap;
	}
	:global(.cbt .dt-cell[data-label='Cause']) {
		min-width: 28ch;
	}
	/* The numbers are short, so the header wraps instead of widening the column. */
	:global(.cbt th[data-align='end'] .dt-th) {
		white-space: normal;
		text-align: right;
	}
	:global(.cbt th[data-align='end'] .dt-th > span:first-child) {
		max-width: 8ch;
	}
	.cbt-note {
		font-size: var(--text-caption);
		color: var(--text-3);
	}
	/* A tool or stage name stays whole; a line breaks only after a comma. */
	.cbt-name {
		white-space: nowrap;
	}
	/* Kind never breaks a word; a session title wraps at spaces only, in a column wide enough for a short title on one line. */
	:global(.cbt .dt-cell[data-label='Kind']) {
		white-space: nowrap;
		min-width: 7ch;
	}
	/* Where never wraps: "earlier messages" and "continuation" stay whole. */
	:global(.cbt .dt-cell[data-label='Where']) {
		white-space: nowrap;
		min-width: 13ch;
	}
	/* A session is one line; the full title is the link's hover text. */
	:global(.cbt .dt-cell[data-label='Session']) {
		min-width: 22ch;
		max-width: 26ch;
	}
	.cbt-session {
		display: block;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	/* Short values and links stay on one line, so the room goes to the cause. */
	:global(.cbt .dt-cell[data-label='When']),
	:global(.cbt .dt-cell[data-label='Gap']),
	:global(.cbt .dt-cell[data-label='Tokens rewritten']),
	:global(.cbt .dt-cell[data-label='Requests']) {
		white-space: nowrap;
	}
	.cbt-link {
		color: var(--interactive-active-fg);
		text-decoration: none;
	}
	.cbt-link:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.cbt-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
</style>
