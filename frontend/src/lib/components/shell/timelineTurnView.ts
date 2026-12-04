import type { RequestSummary, ToolUseDto, OperatorTurnDto } from '$lib/types';
import { isSidecarOrigin, SIDECAR_BAND_LABELS } from '$lib/turn-origins';
import type { MailboxMessage } from '$lib/api/mailbox';
import type { SessionSteeringRow } from '$lib/api/steering';
import { replyView } from './turnReply';

export type ToolCategory = 'read' | 'edit' | 'exec' | 'dispatch';

const READ_LIKE = new Set([
	'Read',
	'ReadFile',
	'View',
	'Grep',
	'Glob',
	'LS',
	'WebFetch',
	'WebSearch'
]);
const EDIT_LIKE = new Set([
	'Edit',
	'MultiEdit',
	'Write',
	'NotebookEdit',
	'NotebookEditCell',
	'TodoWrite'
]);
const EXEC_LIKE = new Set(['Bash', 'BashOutput', 'KillShell']);
const DISPATCH_LIKE = new Set(['Task', 'Agent', 'Workflow']);

export function categoryOf(toolName: string): ToolCategory {
	if (EXEC_LIKE.has(toolName)) return 'exec';
	if (DISPATCH_LIKE.has(toolName)) return 'dispatch';
	if (EDIT_LIKE.has(toolName)) return 'edit';
	if (READ_LIKE.has(toolName)) return 'read';
	return 'read';
}

export function categoryLabel(cat: ToolCategory): string {
	return cat === 'dispatch' ? 'agent' : cat;
}

export function categoryColorVar(cat: ToolCategory): string {
	switch (cat) {
		case 'read':
			return '--status-info-fg';
		case 'edit':
			return '--role-tool-fg';
		case 'exec':
			return '--status-success-fg';
		case 'dispatch':
			return '--data-teal-fg';
	}
}

export type TurnOutcome = OperatorTurnDto['outcome'];

export function outcomeColorVar(outcome: TurnOutcome, streaming: boolean): string {
	if (streaming) return '--status-warning-fg';
	switch (outcome) {
		case 'accepted':
			return '--status-success-fg';
		case 'corrected':
			return '--status-danger-fg';
		case 'shipped':
			return '--status-info-fg';
		case 'abandoned':
			return '--status-danger-fg';
		default:
			return '--text-3';
	}
}

export function outcomeLabel(outcome: TurnOutcome, streaming: boolean): string {
	if (streaming) return 'in flight';
	if (outcome === 'unknown' || outcome === '') return 'in review';
	return outcome;
}

export function formatTokenCount(n: number): string {
	if (n >= 10000) return `${Math.round(n / 1000)}k`;
	if (n >= 1000) return `${(n / 1000).toFixed(1)}k`;
	return String(n);
}

function asStringArray(value: unknown): string[] {
	if (!Array.isArray(value)) return [];
	return value.filter((v): v is string => typeof v === 'string');
}

export function filesTouchedOf(turn: OperatorTurnDto): string[] {
	return asStringArray(turn.files_touched);
}

export function dispatchCountOf(turn: OperatorTurnDto): number {
	const v = turn.agents_dispatched;
	if (typeof v === 'number') return v;
	if (Array.isArray(v)) return v.length;
	return 0;
}

export function turnCollapseKey(turn: Pick<OperatorTurnDto, 'session_id' | 'turn_id'>): string {
	return `timeline-turn:${turn.session_id}:${turn.turn_id}`;
}

function isRecord(value: unknown): value is Record<string, unknown> {
	return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function strField(input: unknown, key: string): string | null {
	if (!isRecord(input)) return null;
	const v = input[key];
	return typeof v === 'string' ? v : null;
}

export function toolTarget(tool: ToolUseDto): string {
	if (tool.file_path) return tool.file_path;
	const input = tool.input;
	const byName: Record<string, string | null> = {
		Bash: strField(input, 'command'),
		BashOutput: strField(input, 'bash_id'),
		Grep: strField(input, 'pattern'),
		Glob: strField(input, 'pattern'),
		WebFetch: strField(input, 'url'),
		WebSearch: strField(input, 'query'),
		Task: strField(input, 'description') ?? strField(input, 'subagent_type'),
		TodoWrite: 'todo list'
	};
	const named = byName[tool.tool_name];
	if (named) return named;
	if (isRecord(input)) {
		for (const v of Object.values(input)) {
			if (typeof v === 'string' && v.length > 0) return v;
		}
	}
	return '';
}

export function toolInputText(tool: ToolUseDto): string {
	if (tool.input === undefined || tool.input === null) return '';
	if (typeof tool.input === 'string') return tool.input;
	try {
		return JSON.stringify(tool.input, null, 2);
	} catch {
		return String(tool.input);
	}
}

export function toolResultText(tool: ToolUseDto): string | null {
	const result = tool.result;
	if (!result) return null;
	const content = result.content;
	if (content === undefined || content === null) return '';
	if (typeof content === 'string') return content;
	try {
		return JSON.stringify(content, null, 2);
	} catch {
		return String(content);
	}
}

export interface TurnToolStats {
	catCounts: Record<ToolCategory, number>;
	errorCount: number;
}

export function computeTurnToolStats(toolCalls: readonly ToolUseDto[]): TurnToolStats {
	const catCounts: Record<ToolCategory, number> = { read: 0, edit: 0, exec: 0, dispatch: 0 };
	let errorCount = 0;
	for (const t of toolCalls) {
		catCounts[categoryOf(t.tool_name)]++;
		if (t.result?.is_error) errorCount++;
	}
	return { catCounts, errorCount };
}

export function toolCallMatchesQuery(tool: ToolUseDto, query: string): boolean {
	if (query.length === 0) return true;
	const q = query.toLowerCase();
	const hay = `${tool.tool_name} ${toolTarget(tool)} #${tool.request_id}`.toLowerCase();
	return hay.includes(q);
}

export function findTurnForRequestId(
	turnsAsc: readonly OperatorTurnDto[],
	requestId: number
): OperatorTurnDto | null {
	let found: OperatorTurnDto | null = null;
	for (const t of turnsAsc) {
		if (t.start_request_id > requestId) break;
		found = t;
	}
	return found;
}

export interface HousekeepingItemView {
	id: number;
	requestNumber: number | null;
	label: string;
	toolName: string | null;
}

export interface HousekeepingRow {
	kind: 'housekeeping';
	anchorId: number;
	items: HousekeepingItemView[];
}

export interface TurnRow {
	kind: 'turn';
	turn: OperatorTurnDto;
	live: boolean;
	firstRequestId: number;
	firstRequestNumber: number | null;
	lastRequestNumber: number | null;
}

export interface MailboxRow {
	kind: 'mailbox';
	message: MailboxMessage;
	variant: 'delivered' | 'queued';
	turn: OperatorTurnDto | null;
}

export interface SteerRow {
	kind: 'steer';
	intervention: SessionSteeringRow;
	anchorId: number;
}

/** One wire turn that carried mailbox messages into the session: the cards, and the injected text itself. */
export interface DeliveryEntry {
	mailbox: MailboxRow[];
	wire: TurnRow;
}

export interface DeliveryInfo {
	message: MailboxMessage;
	/** The wire turn's first request id: where the page jumps to for this delivery. */
	bandId: number;
	firstRequest: number | null;
	lastRequest: number | null;
	/** When the notice was delivered into the session (ISO): the push time, else when the wire turn began. */
	at: string;
	/** The text the proxy injected into the prompt for this delivery. */
	wireText: string;
	/** What the session answered to it. */
	reply: string;
}

/**
 * Mailbox messages together with the teammate-message turn that injected them, and consecutive
 * deliveries of the very same text folded into one (`entries.length` times).
 */
export interface DeliveryRow {
	kind: 'delivery';
	entries: DeliveryEntry[];
}

export type TimelineRow = TurnRow | HousekeepingRow | MailboxRow | SteerRow | DeliveryRow;

export function assertNeverTimelineRow(row: never): never {
	throw new Error(`Unhandled TimelineRow kind: ${JSON.stringify(row)}`);
}

export function timelineRowKey(row: TimelineRow): string {
	switch (row.kind) {
		case 'turn':
			return `t${row.turn.turn_id}:${row.firstRequestId}`;
		case 'housekeeping':
			return `hk${row.anchorId}`;
		case 'mailbox':
			return `m${row.message.message_uuid}`;
		case 'steer':
			return `s${row.intervention.intervention_id}`;
		case 'delivery':
			return `d${row.entries[0]!.wire.turn.turn_id}:${row.entries[0]!.wire.firstRequestId}`;
		default:
			return assertNeverTimelineRow(row);
	}
}

function isLiveStatus(status: string): boolean {
	return status === 'Pending' || status === 'Streaming';
}

function housekeepingLabel(b: RequestSummary): string {
	const origin = b.turn_origin;
	if (origin && isSidecarOrigin(origin)) return SIDECAR_BAND_LABELS[origin];
	const tool = b.tool_names[0];
	if (tool) return tool;
	return `${b.method} ${b.path}`;
}

export function buildTimelineRows(
	bandsAsc: readonly RequestSummary[],
	findTurnForId: (id: number) => OperatorTurnDto | null,
	/** An agent's request is not the turn's own: an open one does not make the turn itself in flight. */
	isAgentRequest: (id: number) => boolean = () => false
): { rows: TimelineRow[]; anchorForRequestId: Map<number, number> } {
	const rows: TimelineRow[] = [];
	const anchorForRequestId = new Map<number, number>();
	let currentHk: HousekeepingItemView[] = [];
	const turnRowIndex = new Map<number, number>();

	const flushHk = (): void => {
		if (currentHk.length === 0) return;
		const anchorId = currentHk[0]!.id;
		for (const it of currentHk) anchorForRequestId.set(it.id, anchorId);
		rows.push({ kind: 'housekeeping', anchorId, items: currentHk });
		currentHk = [];
	};

	for (const b of bandsAsc) {
		const turn = findTurnForId(b.id);
		if (turn === null) {
			currentHk.push({
				id: b.id,
				requestNumber: b.request_number ?? null,
				label: housekeepingLabel(b),
				toolName: b.tool_names[0] ?? null
			});
			continue;
		}
		flushHk();
		anchorForRequestId.set(b.id, turn.start_request_id);
		const live = !isAgentRequest(b.id) && isLiveStatus(b.status);
		const n = b.request_number ?? null;
		const existingIdx = turnRowIndex.get(turn.turn_id);
		if (existingIdx === undefined) {
			rows.push({
				kind: 'turn',
				turn,
				live,
				firstRequestId: b.id,
				firstRequestNumber: n,
				lastRequestNumber: n
			});
			turnRowIndex.set(turn.turn_id, rows.length - 1);
		} else {
			const row = rows[existingIdx];
			if (row && row.kind === 'turn') {
				const next = { ...row };
				if (live) next.live = true;
				if (n !== null) {
					if (next.firstRequestNumber === null || n < next.firstRequestNumber)
						next.firstRequestNumber = n;
					if (next.lastRequestNumber === null || n > next.lastRequestNumber)
						next.lastRequestNumber = n;
				}
				rows[existingIdx] = next;
			}
		}
	}
	flushHk();
	return { rows, anchorForRequestId };
}

export interface MailboxMergeResult {
	rows: TimelineRow[];
	earlierUnloadedCount: number;
}

function firstRequestIdAtOrAfter(
	bandsAsc: readonly RequestSummary[],
	iso: string
): number | null | 'before-loaded' {
	const at = new Date(iso).getTime();
	const first = bandsAsc[0];
	if (first && new Date(first.created_at).getTime() > at) {
		return 'before-loaded';
	}
	for (const b of bandsAsc) {
		if (new Date(b.created_at).getTime() >= at) return b.id;
	}
	return null;
}

function deliveryRequestId(
	message: MailboxMessage,
	bandsAsc: readonly RequestSummary[]
): number | null | 'before-loaded' | 'not-delivered' {
	if (message.sent_request_id !== null) return message.sent_request_id;
	const pushedAt = message.channel_delivered_at ?? message.consumed_at;
	if (!pushedAt) return 'not-delivered';
	return firstRequestIdAtOrAfter(bandsAsc, pushedAt);
}

function normalizedNotice(text: string, ignoreTime: boolean): string {
	const flat = text.replace(/\s+/g, ' ').trim();
	return ignoreTime ? flat.replace(TIMESTAMP_RE, '<time>') : flat;
}

function pushTime(message: MailboxMessage): number | null {
	const at = message.channel_delivered_at ?? message.consumed_at;
	return at ? Date.parse(at) : null;
}

/**
 * Where a message's turn can no longer be: the push of the next message with the same text (times
 * ignored), which a later turn answers. Fixed by the inbox alone, so it does not move as earlier
 * turns load and a message whose own turn is not loaded cannot claim a later copy's turn.
 */
function nextCopyPush(message: MailboxMessage, inbox: readonly MailboxMessage[]): number {
	const own = pushTime(message);
	if (own === null) return Number.POSITIVE_INFINITY;
	const text = normalizedNotice(message.body, true);
	let next = Number.POSITIVE_INFINITY;
	for (const other of inbox) {
		const at = pushTime(other);
		if (at === null || at <= own + 5_000 || at >= next) continue;
		if (normalizedNotice(other.body, true) === text) next = at;
	}
	return next;
}

/**
 * The teammate-message turn that put this message's text on the wire: the first one from the push
 * until the next copy's push whose injected text holds the message, word for word, or, failing that,
 * with the instants it quotes ignored. Matched by text, so a push answered a few requests late still
 * lands on its turn.
 */
function deliveryTurnByText(
	message: MailboxMessage,
	teammateTurns: readonly OperatorTurnDto[],
	claimed: ReadonlySet<number>,
	inbox: readonly MailboxMessage[]
): OperatorTurnDto | null {
	const pushedAt = message.channel_delivered_at ?? message.consumed_at ?? message.queued_at;
	const since = pushedAt ? Date.parse(pushedAt) - 5_000 : Number.NEGATIVE_INFINITY;
	const until = nextCopyPush(message, inbox) - 5_000;
	for (const ignoreTime of [false, true]) {
		const body = normalizedNotice(message.body, ignoreTime);
		if (body.length === 0) return null;
		for (const turn of teammateTurns) {
			const at = Date.parse(turn.created_at);
			if (at < since || at >= until) continue;
			if (ignoreTime && claimed.has(turn.turn_id)) continue;
			if (normalizedNotice(turn.user_prompt, ignoreTime).includes(body)) return turn;
		}
	}
	return null;
}

export function mergeMailboxRows(
	rows: readonly TimelineRow[],
	inboxMessages: readonly MailboxMessage[],
	findTurnForId: (id: number) => OperatorTurnDto | null,
	bandsAsc: readonly RequestSummary[] = []
): MailboxMergeResult {
	const turnRowIndex = new Map<number, number>();
	const teammateTurns: OperatorTurnDto[] = [];
	rows.forEach((r, i) => {
		if (r.kind !== 'turn') return;
		turnRowIndex.set(r.turn.turn_id, i);
		if (r.turn.prompt_kind === 'teammate-message') teammateTurns.push(r.turn);
	});
	teammateTurns.sort((a, b) => Date.parse(a.created_at) - Date.parse(b.created_at));
	const claimed = new Set<number>();

	const attachByTurnId = new Map<number, MailboxRow[]>();
	const queued: MailboxRow[] = [];
	const deliveredAfterLoaded: MailboxRow[] = [];
	let earlierUnloadedCount = 0;

	for (const message of inboxMessages) {
		const byText = deliveryTurnByText(message, teammateTurns, claimed, inboxMessages);
		if (byText !== null) {
			claimed.add(byText.turn_id);
			const row: MailboxRow = { kind: 'mailbox', message, variant: 'delivered', turn: byText };
			const existing = attachByTurnId.get(byText.turn_id);
			if (existing) existing.push(row);
			else attachByTurnId.set(byText.turn_id, [row]);
			continue;
		}
		const requestId = deliveryRequestId(message, bandsAsc);
		if (requestId === 'not-delivered') {
			queued.push({ kind: 'mailbox', message, variant: 'queued', turn: null });
			continue;
		}
		if (requestId === 'before-loaded') {
			earlierUnloadedCount++;
			continue;
		}
		if (requestId === null) {
			deliveredAfterLoaded.push({ kind: 'mailbox', message, variant: 'delivered', turn: null });
			continue;
		}
		const turn = findTurnForId(requestId);
		if (turn === null || !turnRowIndex.has(turn.turn_id)) {
			earlierUnloadedCount++;
			continue;
		}
		const row: MailboxRow = { kind: 'mailbox', message, variant: 'delivered', turn };
		const existing = attachByTurnId.get(turn.turn_id);
		if (existing) existing.push(row);
		else attachByTurnId.set(turn.turn_id, [row]);
	}

	const out: TimelineRow[] = [];
	for (const row of rows) {
		if (row.kind === 'turn') {
			const attached = attachByTurnId.get(row.turn.turn_id);
			if (attached) out.push(...attached);
		}
		out.push(row);
	}
	out.push(...deliveredAfterLoaded);
	out.push(...queued);

	return { rows: out, earlierUnloadedCount };
}

const TIMESTAMP_RE = /\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2}(?:\.\d+)?(?: UTC|Z)?/g;

/**
 * A notice with what varies per copy taken out: the instants it quotes ("idle since 14:20:55"), the
 * background job it names and the agent that ended. Copies that match this way are one notice.
 */
export function noticeSignature(message: MailboxMessage): string {
	const body = message.body
		.replace(TIMESTAMP_RE, '<time>')
		.replace(/Background job \S+ \(.*?\)/g, 'Background job <job>')
		.replace(/agent [0-9a-f]{8,}/g, 'agent <agent>');
	return `${message.from_session_uuid ?? ''}\u0001${body}`;
}

/** One card of a delivery: a notice, with every copy of it that arrived next to each other. */
export interface NoticeFold {
	message: MailboxMessage;
	turn: OperatorTurnDto | null;
	/** Each copy's delivery, oldest first; one entry when the notice arrived once. */
	copies: DeliveryInfo[];
}

/** The background job a notice names ("Background job b3tr9opx0 (...)"), when it names one. */
export function noticeJobId(message: MailboxMessage): string | null {
	return /Background job (\S+) \(/.exec(message.body)?.[1] ?? null;
}

/** What the notice calls its job ("Background job b3tr9opx0 (Start it) ..." gives "Start it"). */
export function noticeJobDescription(message: MailboxMessage): string | null {
	return /Background job \S+ \((.*?)\)/.exec(message.body)?.[1]?.trim() || null;
}

/**
 * The cards of a delivery row, one per kind of notice: every copy whose signature matches (times, job
 * ids and agent ids ignored) folds into the first, with each copy kept for its disclosure. The row
 * holds only deliveries and From mike lines, so the cards in it are neighbours.
 */
export function foldDeliveryCards(row: DeliveryRow): NoticeFold[] {
	const folds = new Map<string, NoticeFold>();
	const repliedBands = new Set<number>();
	for (const entry of row.entries) {
		const bandId = entry.wire.turn.start_request_id;
		const reply = replyView(entry.wire.turn).text;
		for (const card of entry.mailbox) {
			const message = card.message;
			const copy: DeliveryInfo = {
				message,
				bandId,
				firstRequest: entry.wire.firstRequestNumber,
				lastRequest: entry.wire.lastRequestNumber,
				at: message.channel_delivered_at ?? message.consumed_at ?? entry.wire.turn.created_at,
				wireText: entry.wire.turn.user_prompt,
				// A wire turn answers all its cards at once: its reply sits on the first copy that shows it.
				reply: repliedBands.has(bandId) ? '' : reply
			};
			repliedBands.add(bandId);
			const signature = noticeSignature(message);
			const fold = folds.get(signature);
			if (fold) fold.copies.push(copy);
			else folds.set(signature, { message, turn: card.turn, copies: [copy] });
		}
	}
	const out = [...folds.values()];
	for (const fold of out) fold.copies.sort((a, b) => Date.parse(a.at) - Date.parse(b.at));
	return out;
}

/**
 * A mailbox message is shown through the teammate-message turn that put its text on the wire, not
 * beside it: the turn's row folds into the message cards it delivered. Deliveries that follow one
 * another with identical text become one entry list.
 */
export function groupWireDeliveries(
	rows: readonly TimelineRow[],
	/** A wire turn that did work of its own (tool calls, agents) also keeps its turn row after the cards. */
	didWork: (turn: OperatorTurnDto) => boolean = () => false
): TimelineRow[] {
	const out: TimelineRow[] = [];
	let pending: MailboxRow[] = [];
	/** Where the delivery row of the current run sits in `out`; a run holds only deliveries and From mike lines. */
	let runAt = -1;
	const flush = (): void => {
		if (pending.length > 0) runAt = -1;
		out.push(...pending);
		pending = [];
	};
	for (const row of rows) {
		if (row.kind === 'mailbox' && row.variant === 'delivered' && row.turn !== null) {
			if (pending.length > 0 && pending[0]!.turn!.turn_id !== row.turn.turn_id) flush();
			pending.push(row);
			continue;
		}
		if (
			row.kind === 'turn' &&
			row.turn.prompt_kind === 'teammate-message' &&
			pending.length > 0 &&
			pending[0]!.turn!.turn_id === row.turn.turn_id
		) {
			const entry: DeliveryEntry = { mailbox: pending, wire: row };
			pending = [];
			const run = runAt >= 0 ? out[runAt] : undefined;
			if (run?.kind === 'delivery') {
				out[runAt] = { kind: 'delivery', entries: [...run.entries, entry] };
			} else {
				runAt = out.length;
				out.push({ kind: 'delivery', entries: [entry] });
			}
			if (didWork(row.turn)) out.push(row);
			continue;
		}
		flush();
		if (!(row.kind === 'turn' && row.turn.prompt_kind === 'teammate-message')) runAt = -1;
		out.push(row);
	}
	flush();
	return out;
}

export interface SteerMergeResult {
	rows: TimelineRow[];
	earlierUnloadedCount: number;
}

export function mergeSteerRows(
	rows: readonly TimelineRow[],
	interventions: readonly SessionSteeringRow[],
	anchorForRequestId: ReadonlyMap<number, number>
): SteerMergeResult {
	const rowIndexByAnchor = new Map<number, number>();
	rows.forEach((row, i) => {
		if (row.kind === 'turn') rowIndexByAnchor.set(row.turn.start_request_id, i);
		else if (row.kind === 'housekeeping') rowIndexByAnchor.set(row.anchorId, i);
	});

	const attachByRowIndex = new Map<number, SteerRow[]>();
	let earlierUnloadedCount = 0;

	for (const intervention of interventions) {
		const anchorRequestId = intervention.trigger_request_id ?? intervention.sent_request_id;
		const hostAnchor =
			anchorRequestId === null ? undefined : anchorForRequestId.get(anchorRequestId);
		const rowIdx = hostAnchor === undefined ? undefined : rowIndexByAnchor.get(hostAnchor);
		if (hostAnchor === undefined || rowIdx === undefined) {
			earlierUnloadedCount++;
			continue;
		}
		const steerRow: SteerRow = { kind: 'steer', intervention, anchorId: hostAnchor };
		const existing = attachByRowIndex.get(rowIdx);
		if (existing) existing.push(steerRow);
		else attachByRowIndex.set(rowIdx, [steerRow]);
	}

	const out: TimelineRow[] = [];
	rows.forEach((row, i) => {
		out.push(row);
		const attached = attachByRowIndex.get(i);
		if (attached) out.push(...attached);
	});

	return { rows: out, earlierUnloadedCount };
}

export type RoleFilter = 'all' | 'prompts' | 'tools' | 'errors' | 'dispatch';

export function turnVisible(
	turn: OperatorTurnDto,
	toolCalls: readonly ToolUseDto[],
	role: RoleFilter,
	tool: string,
	query: string
): boolean {
	if (role === 'errors' && turn.tool_error_count === 0) return false;
	if (role === 'dispatch' && dispatchCountOf(turn) === 0) return false;
	if (tool !== 'all' && !toolCalls.some((t) => t.tool_name === tool)) return false;
	if (query.length > 0) {
		const q = query.toLowerCase();
		const numMatch = /^#?\d+$/.test(q);
		if (numMatch) {
			const n = Number(q.replace('#', ''));
			if (n >= turn.start_request_number && n <= turn.end_request_number) return true;
		}
		const hay = `${turn.user_prompt} ${turn.stop_response ?? turn.final_assistant_text} ${toolCalls
			.map((t) => `${t.tool_name} ${toolTarget(t)}`)
			.join(' ')}`.toLowerCase();
		if (!hay.includes(q)) return false;
	}
	return true;
}

export function splitFirstLine(text: string): { first: string; rest: string; hasMore: boolean } {
	const nl = text.indexOf('\n');
	if (nl === -1) return { first: text, rest: '', hasMore: false };
	const rest = text.slice(nl + 1).replace(/^\n+/, '');
	return { first: text.slice(0, nl), rest, hasMore: rest.trim().length > 0 };
}

export function highlightSegments(
	text: string,
	query: string
): Array<{ text: string; mark: boolean }> {
	if (query.length === 0) return [{ text, mark: false }];
	const lc = text.toLowerCase();
	const ql = query.toLowerCase();
	if (!lc.includes(ql)) return [{ text, mark: false }];
	const out: Array<{ text: string; mark: boolean }> = [];
	let i = 0;
	for (;;) {
		const idx = lc.indexOf(ql, i);
		if (idx < 0) {
			if (i < text.length) out.push({ text: text.slice(i), mark: false });
			break;
		}
		if (idx > i) out.push({ text: text.slice(i, idx), mark: false });
		out.push({ text: text.slice(idx, idx + ql.length), mark: true });
		i = idx + ql.length;
	}
	return out;
}

export type TimelineBodyState = 'not-found' | 'skeleton' | 'empty' | 'content';

export function timelineBodyState(state: {
	notFound: boolean;
	loading: boolean;
	hasDetail: boolean;
	bandCount: number;
}): TimelineBodyState {
	if (state.notFound) return 'not-found';
	if (state.loading && !state.hasDetail) return 'skeleton';
	if (state.bandCount === 0) return 'empty';
	return 'content';
}

export interface SentinelRect {
	top: number;
	bottom: number;
}

export const AUTO_LOAD_FOLD_MARGIN_PX = 24;

export function shouldAutoLoadOlder(geometry: {
	scrollTop: number;
	topThreshold: number;
	foldOffset: number;
	viewportHeight: number;
	sentinelRect: SentinelRect | undefined;
}): boolean {
	const { scrollTop, topThreshold, foldOffset, viewportHeight, sentinelRect } = geometry;
	if (sentinelRect === undefined) return false;
	if (scrollTop <= topThreshold) return true;
	if (sentinelRect.bottom <= 0) return false;
	if (sentinelRect.top >= viewportHeight) return false;
	return sentinelRect.top <= foldOffset + AUTO_LOAD_FOLD_MARGIN_PX;
}

export type LedgerCellState = 'unavailable' | 'empty' | 'pending' | 'loaded';

export function ledgerCellState(
	ledgerUnavailable: boolean,
	ledgerLoaded: boolean,
	mappedCount: number
): LedgerCellState {
	if (ledgerUnavailable) return 'unavailable';
	if (!ledgerLoaded) return 'pending';
	return mappedCount === 0 ? 'empty' : 'loaded';
}

/** The calls one agent made, listed under the turn that dispatched it. */
export interface AgentCallGroup {
	key: string;
	label: string;
	/** The Agent call that started it, when that call is known. */
	dispatchToolId: string | null;
	calls: ToolUseDto[];
}

export interface TurnToolAssignment {
	/** The session's own calls, by the turn whose window holds their request. */
	own: Map<number, ToolUseDto[]>;
	/** Calls its agents made, by the turn that dispatched each agent. */
	agents: Map<number, AgentCallGroup[]>;
}

/** An agent as the flow names it: its key, label, and the request and Agent call that dispatched it. */
export interface AgentLookup {
	agentOfRequest: ReadonlyMap<
		number,
		{ key: string; label: string; dispatchRequestId: number | null; dispatchToolId: string | null }
	>;
}

/**
 * Each tool call goes to the turn it belongs to. A call made by an agent is marked by the agent's own
 * id on its request (the flow's agent of that request), and it goes under the turn whose request
 * dispatched that agent, never to whichever turn happened to be open while it ran. Without the flow,
 * the request's agent instance and its recorded dispatch request stand in.
 */
export function assignToolCallsToTurns(
	rows: readonly ToolUseDto[],
	findTurnForId: (requestId: number) => OperatorTurnDto | null,
	lookup: AgentLookup | null,
	dispatchRequestIdOf: (requestId: number) => number | null
): TurnToolAssignment {
	const own = new Map<number, ToolUseDto[]>();
	const groups = new Map<string, { turnId: number; group: AgentCallGroup }>();
	for (const row of rows) {
		const ref = lookup?.agentOfRequest.get(row.request_id);
		const byInstance = !lookup && row.agent_instance_id != null;
		if (!ref && !byInstance) {
			if (lookup && row.agent_instance_id != null) continue;
			const turn = findTurnForId(row.request_id);
			if (!turn) continue;
			const list = own.get(turn.turn_id);
			if (list) list.push(row);
			else own.set(turn.turn_id, [row]);
			continue;
		}
		const key = ref ? ref.key : `instance:${row.agent_instance_id}`;
		const found = groups.get(key);
		if (found) {
			found.group.calls.push(row);
			continue;
		}
		// An agent with no recorded dispatch (an unresolved worker) stays under the turn of its first call.
		const dispatchRequestId = ref ? ref.dispatchRequestId : dispatchRequestIdOf(row.request_id);
		const turn = findTurnForId(dispatchRequestId ?? row.request_id);
		if (!turn) continue;
		groups.set(key, {
			turnId: turn.turn_id,
			group: {
				key,
				label: ref?.label ?? row.agent_name ?? 'agent',
				dispatchToolId: ref?.dispatchToolId ?? null,
				calls: [row]
			}
		});
	}
	const byOrder = (a: ToolUseDto, b: ToolUseDto): number =>
		a.request_id - b.request_id || a.ord - b.ord;
	for (const list of own.values()) list.sort(byOrder);
	const agents = new Map<number, AgentCallGroup[]>();
	for (const { turnId, group } of groups.values()) {
		group.calls.sort(byOrder);
		const list = agents.get(turnId);
		if (list) list.push(group);
		else agents.set(turnId, [group]);
	}
	return { own, agents };
}

/**
 * Agents running now, by the turn that dispatched each (an agent with no recorded dispatch, by the turn
 * of its first request). `runningKeys` come from the session's one run state.
 */
export function agentsRunningByTurn(
	lookup: AgentLookup | null,
	runningKeys: readonly string[],
	findTurnForId: (requestId: number) => OperatorTurnDto | null
): Map<number, number> {
	const out = new Map<number, number>();
	if (lookup === null || runningKeys.length === 0) return out;
	const running = new Set(runningKeys);
	const firstRequest = new Map<string, { id: number; dispatchRequestId: number | null }>();
	for (const [requestId, ref] of lookup.agentOfRequest) {
		if (!running.has(ref.key)) continue;
		const seen = firstRequest.get(ref.key);
		if (seen === undefined || requestId < seen.id)
			firstRequest.set(ref.key, { id: requestId, dispatchRequestId: ref.dispatchRequestId });
	}
	for (const { id, dispatchRequestId } of firstRequest.values()) {
		const turn = findTurnForId(dispatchRequestId ?? id);
		if (turn) out.set(turn.turn_id, (out.get(turn.turn_id) ?? 0) + 1);
	}
	return out;
}
