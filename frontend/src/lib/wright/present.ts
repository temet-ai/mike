import type {
	ActionState,
	FollowupKind,
	FollowupLimits,
	FollowupState,
	RepairState,
	SteerChange,
	WrightAction,
	WrightFollowup,
	WrightMessage,
	WrightProblem,
	WrightRemedy
} from '$lib/api/wright';
import { toolDisplayName } from '$lib/components/tool-calls/toolSummary';
import { machineLabel } from '$lib/format';

/**
 * What the Wright page says about the rows its API returns. Pure functions, so the wording and
 * the links are tested without a browser.
 */

export type LinkKind = 'problem' | 'action' | 'undo' | 'measure' | 'fix' | 'evidence';

export interface WrightLink {
	kind: LinkKind;
	text: string;
	href?: string;
	external?: boolean;
}

const CHECK_TITLES: Record<string, string> = {
	tool_contract_errors: 'A tool called with the wrong inputs',
	session_tool_errors: 'Tool calls failing in sessions',
	mcp_tool_errors: "mike's own tools failing",
	hook_errors: 'A hook refusing or failing',
	slow_queries: 'Slow database queries',
	log_warnings: "Warnings in mike's log",
	log_errors: "Errors in mike's log",
	request_failures: 'Requests failing',
	llm_role_errors: "A mike worker's model calls failing",
	undelivered_mail: 'Mail waiting for a seat that is not reading',
	wright_followups: 'Wright follow-ups'
};

export function humanise(code: string): string {
	const words = code.replace(/[_-]+/g, ' ').trim();
	return words.length === 0 ? code : words.charAt(0).toUpperCase() + words.slice(1);
}

/** One name per kind: Open now's groups, follow-ups and the triage queue all use it. */
export function problemTitle(checkName: string): string {
	return CHECK_TITLES[checkName] ?? humanise(checkName);
}

function minutesText(hours: number): string {
	const minutes = Math.round(hours * 60);
	if (minutes < 120) return `${minutes} min`;
	return `${Math.round(hours * 10) / 10} h`;
}

/** One spelling for every time window: "60 min", "24 h", "14 days", whichever key or string carried it. */
function windowText(key: string, value: number | string): string | null {
	if (typeof value === 'string') {
		const match = /^(\d+(?:\.\d+)?)\s*(min(?:ute)?s?|h(?:ours?)?|d(?:ays?)?)$/i.exec(value.trim());
		if (match === null) return value;
		const amount = Number(match[1]);
		const unit = match[2]!.toLowerCase();
		if (unit.startsWith('m')) return minutesText(amount / 60);
		if (unit.startsWith('h')) return minutesText(amount);
		return `${amount} ${amount === 1 ? 'day' : 'days'}`;
	}
	if (key === 'window_hours') return minutesText(value);
	if (key === 'window_minutes') return minutesText(value / 60);
	if (key === 'window_days') return `${value} ${value === 1 ? 'day' : 'days'}`;
	return null;
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** The figures a problem row names first, in this order; the rest wait in the row's hover. */
const LEADING_FIGURES = ['mean_ms', 'max_ms', 'calls', 'rows_per_call'];

/** `window_mean_ms` and `mean_ms_since_counted` are the same figure as `mean_ms`: one name for the pair. */
function figureStem(key: string): string {
	return key.replace(/^window_/, '').replace(/_since_counted$/, '');
}

/** Two decimals under 1,000; a figure of a thousand or more is a whole number. */
function figureNumber(value: number): string {
	return value.toLocaleString('en-GB', { maximumFractionDigits: Math.abs(value) >= 1000 ? 0 : 2 });
}

/** A duration the way it is read: "820 ms", "3.3 s", "2 min 47 s". */
export function durationText(ms: number): string {
	if (Math.abs(ms) < 1000) return `${figureNumber(ms)} ms`;
	if (Math.abs(ms) < 60_000) return `${Math.round(ms / 100) / 10} s`;
	const seconds = Math.round(ms / 1000);
	return `${Math.floor(seconds / 60)} min ${seconds % 60} s`;
}

/** "rows" for 13, "row" for 1: the plain nouns evidence keys name. */
function countNoun(noun: string, value: number): string {
	return value === 1 && noun.endsWith('s') ? noun.slice(0, -1) : noun;
}

const PER_ARTICLE: Record<string, string> = {
	hour: 'an hour',
	day: 'a day',
	minute: 'a minute',
	call: 'a call',
	request: 'a request',
	session: 'a session'
};

/** One figure in words, value first then its unit: "13 rows a call", "60 calls an hour", "9 left undone". */
function figureWords(key: string, value: number, evidence: Record<string, unknown>): string {
	const stem = figureStem(key);
	if (stem.endsWith('_ms'))
		return `${humanise(stem.slice(0, -3)).toLowerCase()} ${durationText(value)}`;
	if (key === 'calls' && typeof evidence.window_calls === 'number') {
		return `${figureNumber(value)} in all`;
	}
	if (stem === 'calls') return `${figureNumber(value)} ${value === 1 ? 'call' : 'calls'}`;
	if (key === 'left_undone') {
		return typeof evidence.total === 'number'
			? `${figureNumber(value)} of ${figureNumber(evidence.total)} left undone`
			: `${figureNumber(value)} left undone`;
	}
	if (key === 'failures' && typeof evidence.sessions === 'number') {
		const sessions = evidence.sessions;
		return `${figureNumber(value)} ${countNoun('failures', value)} in ${figureNumber(sessions)} ${countNoun('sessions', sessions)}`;
	}
	const per = /^(.+)_per_(.+)$/.exec(stem);
	if (per !== null) {
		const noun = humanise(per[1]!).toLowerCase();
		const unit = per[2]!;
		return `${figureNumber(value)} ${countNoun(noun, value)} ${PER_ARTICLE[unit] ?? `per ${unit}`}`;
	}
	return `${figureNumber(value)} ${countNoun(humanise(stem).toLowerCase(), value)}`;
}

/**
 * Numbers in the latest evidence, one text each, the most telling first. A figure that repeats
 * another's value under a related key (`mean_ms` beside `window_mean_ms`) is left out, keeping the
 * window one. The full evidence is in the problem's detail.
 */
export function evidenceFigures(evidence: Record<string, unknown>): string[] {
	const found: { key: string; stem: string; text: string; value: number | string }[] = [];
	if (typeof evidence.repair_id === 'number' && typeof evidence.reason === 'string') {
		found.push({ key: 'reason', stem: 'reason', text: evidence.reason, value: evidence.reason });
	}
	for (const [key, value] of Object.entries(evidence)) {
		if (typeof value === 'number' && value === 0) continue;
		const windowed =
			(typeof value === 'number' && /^window_(hours|minutes|days)$/.test(key)) ||
			(typeof value === 'string' && key === 'window');
		const asWindow = windowed ? windowText(key, value as number | string) : null;
		if (windowed && asWindow !== null) {
			found.push({
				key,
				stem: 'window',
				text: `last ${asWindow}`,
				value: value as number | string
			});
		} else if (key === 'of_lessons' && typeof evidence.lessons === 'number') {
			continue;
		} else if (
			key === 'lessons' &&
			typeof value === 'number' &&
			typeof evidence.of_lessons === 'number'
		) {
			found.push({
				key,
				stem: key,
				text: `${figureNumber(value)} of ${figureNumber(evidence.of_lessons)} lessons`,
				value
			});
		} else if (key === 'total' && typeof evidence.left_undone === 'number') {
			continue;
		} else if (
			key === 'sessions' &&
			typeof evidence.failures === 'number' &&
			evidence.failures !== 0
		) {
			continue;
		} else if (typeof value === 'number' && !key.endsWith('_id') && !key.endsWith('_run')) {
			found.push({
				key,
				stem: figureStem(key),
				text: figureWords(key, value, evidence),
				value
			});
		}
	}
	const kept = found.filter((figure) => {
		const same = found.filter((o) => o.stem === figure.stem && o.value === figure.value);
		return (same.find((o) => o.key.startsWith('window_')) ?? same[0]) === figure;
	});
	/** The window figure of a stem leads; the all-time figure of the same stem waits behind the rest. */
	const rank = (figure: (typeof kept)[number]): number => {
		const at = LEADING_FIGURES.indexOf(figure.stem);
		const rest = at === -1 ? LEADING_FIGURES.length : at;
		const windowed = kept.some((o) => o.stem === figure.stem && o.key.startsWith('window_'));
		return windowed && !figure.key.startsWith('window_') ? rest + 100 : rest;
	};
	return kept
		.map((figure, index) => ({ figure, index }))
		.sort((a, b) => rank(a.figure) - rank(b.figure) || a.index - b.index)
		.map(({ figure }) => figure.text);
}

/** How many characters of a statement the stored resource keeps after its "query <id>: " prefix. */
const RESOURCE_QUERY_CHARS = 120;
const QUERY_RESOURCE = /^query \S+: ([\s\S]*)$/;

/**
 * What a row shows for its resource. A query's full statement is shown when the API has it. The
 * stored resource is a deliberately cut form, so when only that exists a full-length query gets an
 * ellipsis and its hover says the rest was not kept.
 */
export function resourceDisplay(
	statement: string | null | undefined,
	resource: string,
	check?: string,
	evidence?: Record<string, unknown>
): { text: string; title: string } {
	if (statement) return { text: statement, title: statement };
	if (check === 'wright_repairs' && /^\d+$/.test(resource)) {
		const state = evidence?.state;
		const text =
			typeof state === 'string'
				? `Repair ${resource} · ${humanise(state).toLowerCase()}`
				: `Repair ${resource}`;
		return { text, title: text };
	}
	const body = QUERY_RESOURCE.exec(resource)?.[1];
	if (body !== undefined && body.length >= RESOURCE_QUERY_CHARS) {
		return {
			text: `${resource}…`,
			title: `${resource}…\n\nThe full query text was not kept; this is its first ${RESOURCE_QUERY_CHARS} characters.`
		};
	}
	return { text: resource, title: resource };
}

export interface ProblemGroup {
	check: string;
	title: string;
	rows: WrightProblem[];
	/** Figures every row of the group carries: the group's heading says them once. */
	shared: string[];
	/** When every row of a group of two or more was last seen, if they agree: the heading says it once. */
	lastSeen: string | null;
}

/** Problems grouped by the check that raised them, in the order each kind first appears. */
export function groupProblemsByKind(rows: readonly WrightProblem[]): ProblemGroup[] {
	const byCheck = new Map<string, WrightProblem[]>();
	for (const row of rows) {
		const list = byCheck.get(row.check_name) ?? [];
		list.push(row);
		byCheck.set(row.check_name, list);
	}
	return [...byCheck].map(([check, list]) => {
		const lists = list.map((p) => evidenceFigures(p.latest_evidence));
		const shared =
			list.length < 2
				? []
				: (lists[0] ?? []).filter((figure) => lists.every((l) => l.includes(figure)));
		const seen = list.length < 2 ? null : commonState(list.map((p) => dayAndTime(p.last_seen_at)));
		return { check, title: problemTitle(check), rows: list, shared, lastSeen: seen };
	});
}

/**
 * Links from a problem to the places its evidence lives. A request id links to the inspect API's
 * request (the SPA has no request route without its session); a session id, a tool and a thread
 * link to their pages. A log file has no page, so it is a label.
 */
export function problemLinks(problem: WrightProblem): WrightLink[] {
	const evidence = problem.latest_evidence;
	const links: WrightLink[] = [
		{ kind: 'problem', text: `Problem ${problem.id}`, href: `#problem-${problem.id}` }
	];
	const sessionId = ['session_id', 'session_uuid', 'last_session_id']
		.map((key) => evidence[key])
		.find((value): value is string => typeof value === 'string' && UUID.test(value));
	const requestId = ['last_request_id', 'first_request_id']
		.map((key) => evidence[key])
		.find((value): value is number => typeof value === 'number');
	if (sessionId !== undefined && requestId !== undefined) {
		links.push({
			kind: 'evidence',
			text: `Request ${requestId}`,
			href: `/sessions/${sessionId}/requests/${requestId}`
		});
	} else if (requestId !== undefined) {
		links.push({
			kind: 'evidence',
			text: `Request ${requestId}`,
			href: `/api/requests/${requestId}`,
			external: true
		});
	}
	if (sessionId !== undefined) {
		links.push({ kind: 'evidence', text: 'Session', href: `/sessions/${sessionId}` });
	} else if (UUID.test(problem.resource)) {
		links.push({
			kind: 'evidence',
			text: 'The session it concerns',
			href: `/sessions/${problem.resource}`
		});
	}
	const tool = evidence.tool;
	if (typeof tool === 'string' && tool.length > 0) {
		links.push({
			kind: 'evidence',
			text: `Tool errors for ${toolDisplayName(tool)}`,
			href: `/tools?tool_name=${encodeURIComponent(tool)}`
		});
	}
	const file = evidence.file;
	if (typeof file === 'string' && file.length > 0) {
		links.push({ kind: 'evidence', text: `Log ${file}` });
	}
	return links;
}

const ACTION_STATE: Record<
	ActionState,
	{ label: string; tone: 'active' | 'muted' | 'warning' | 'error' | 'analyzed' }
> = {
	claimed: { label: 'Starting', tone: 'analyzed' },
	applied: { label: 'Applied', tone: 'analyzed' },
	verified: { label: 'Verified', tone: 'active' },
	failed: { label: 'Failed', tone: 'error' },
	refused: { label: 'Refused', tone: 'warning' },
	undone: { label: 'Undone', tone: 'muted' },
	undo_conflict: { label: 'Undo blocked', tone: 'warning' },
	ineffective: { label: 'No change', tone: 'muted' }
};

export function actionStateBadge(state: ActionState): { label: string; tone: string } {
	return ACTION_STATE[state] ?? { label: humanise(state), tone: 'muted' };
}

/** What an action did to its problem's measure, in plain words. Null while it is unknown. */
export function actionMeasure(
	action: WrightAction,
	problem: WrightProblem | undefined
): string | null {
	if (action.state === 'ineffective')
		return 'The problem was still open after the passes this fix waits for.';
	if (action.state === 'verified') {
		return problem?.state === 'healthy'
			? 'The problem passed its check again after this action.'
			: 'The state was read again after acting and matched. The problem has not passed its check yet.';
	}
	return null;
}

export function remedyTitle(name: string): string {
	return humanise(name);
}

export interface FixVerdict {
	label: string;
	tone: 'active' | 'muted' | 'warning' | 'analyzed';
	line: string;
}

/**
 * Whether a known fix moved its measure, from the actions it took that are on screen: an action
 * that was `verified` cleared its problem, one that is `ineffective` did not.
 */
export function fixVerdict(remedy: WrightRemedy, actions: WrightAction[]): FixVerdict {
	const mine = actions.filter((a) => a.remedy === remedy.name);
	const verified = mine.filter((a) => a.state === 'verified').length;
	const ineffective = mine.filter((a) => a.state === 'ineffective').length;
	const seen = `In the ${mine.length} of its actions listed here`;
	const counted =
		mine.length === 0
			? 'It has not acted yet.'
			: `${seen}: ${verified} cleared the problem, ${ineffective} did not.`;
	if (remedy.paused_at !== null) {
		return {
			label: 'Paused',
			tone: 'warning',
			line: remedy.pause_reason ?? 'Paused. No reason was recorded.'
		};
	}
	if (!remedy.enabled) {
		return {
			label: ineffective > 0 || remedy.ineffective_runs > 0 ? 'No change · off' : 'Off',
			tone: 'muted',
			line:
				remedy.ineffective_runs > 0
					? `Turned off after ${remedy.ineffective_runs} runs that left the problem open. ${counted}`
					: `Switched off. ${counted}`
		};
	}
	if (verified > 0 && ineffective === 0) return { label: 'Better', tone: 'active', line: counted };
	if (ineffective > 0 && verified === 0)
		return { label: 'No change', tone: 'muted', line: counted };
	return { label: 'Measuring', tone: 'analyzed', line: counted };
}

export interface RepairStep {
	state: RepairState;
	label: string;
	status: 'done' | 'current' | 'todo';
}

const REPAIR_PATH: { state: RepairState; label: string }[] = [
	{ state: 'prepared', label: 'Prepared' },
	{ state: 'gating', label: 'Checked by the push hook' },
	{ state: 'landed', label: 'Landed on main' },
	{ state: 'deployed', label: 'Deployed' },
	{ state: 'healthy', label: 'Healthy' }
];

/** A repair is a path from prepared to healthy; it can also stop at `gate_failed` or `refused`. */
export function repairSteps(state: RepairState): RepairStep[] {
	const stoppedAt: Partial<Record<RepairState, number>> = {
		editing: 0,
		refused: 0,
		gate_failed: 1,
		batched: 1,
		dropped: 1,
		ineffective: 3
	};
	const reached = stoppedAt[state] ?? REPAIR_PATH.findIndex((step) => step.state === state);
	return REPAIR_PATH.map((step, i) => ({
		...step,
		status: i < reached ? 'done' : i === reached ? 'current' : 'todo'
	}));
}

export const REPAIR_STOPPED: Partial<Record<RepairState, string>> = {
	gate_failed: 'The push hook failed on this change, so it was not landed.',
	refused: 'Refused: the change touches something Wright may not change.',
	dropped: "Taken off the day's branch before it landed.",
	ineffective: 'Deployed, but the problem came back or never went away.'
};

export type ChangeIcon =
	| 'pause'
	| 'resume'
	| 'open'
	| 'limit'
	| 'skip'
	| 'pin'
	| 'order'
	| 'merge'
	| 'separate'
	| 'group'
	| 'ungroup'
	| 'other';

export interface SteerView {
	icon: ChangeIcon;
	title: string;
	detail: string;
	/** Where the change points: the rows of the causes it names, on this page. */
	links: { text: string; href: string }[];
}

/** Whole numbers named by a steer field, in the order given; anything else is left out. */
function idList(value: unknown): number[] {
	return Array.isArray(value)
		? value.filter((v): v is number => typeof v === 'number' && Number.isFinite(v))
		: [];
}

/** "19", "19 and 318", "19, 318 and 400". */
function joinIds(ids: number[]): string {
	if (ids.length <= 1) return ids.map(String).join('');
	return `${ids.slice(0, -1).join(', ')} and ${ids.at(-1)}`;
}

/** "cause 19", "causes 19 and 318", or just "causes" when the steer names none. */
function causeWords(ids: number[]): string {
	if (ids.length === 0) return 'causes';
	return `${ids.length === 1 ? 'cause' : 'causes'} ${joinIds(ids)}`;
}

const causeLinks = (ids: number[]): SteerView['links'] =>
	ids.map((id) => ({ text: `Cause ${id}`, href: `#cause-${id}` }));

function causeSteer(kind: string, change: SteerChange): SteerView | null {
	const one = idList([change.cause_id]);
	const many = idList(change.cause_ids);
	const into = idList([change.into]);
	switch (kind) {
		case 'pin_cause':
			return {
				icon: 'pin',
				title: `Pin ${causeWords(one)}`,
				detail: 'A pinned cause comes before every unpinned one.',
				links: causeLinks(one)
			};
		case 'unpin_cause':
			return {
				icon: 'pin',
				title: `Unpin ${causeWords(one)}`,
				detail: 'It goes back to its place by score.',
				links: causeLinks(one)
			};
		case 'set_cause_priority': {
			const reset = change.priority === null || change.priority === undefined;
			return {
				icon: 'order',
				title: `${reset ? 'Reset the order of' : 'Set the order of'} ${causeWords(one)}`,
				detail: reset
					? 'The formula decides its place again.'
					: `Ranked as ${text(change.priority)} instead of by the formula.`,
				links: causeLinks(one)
			};
		}
		case 'merge_causes':
			return {
				icon: 'merge',
				title: `Merge ${causeWords(many)} into ${into.length > 0 ? joinIds(into) : 'one cause'}`,
				detail: 'Their problems move into it. Separate on the kept cause undoes this.',
				links: causeLinks([...into, ...many])
			};
		case 'separate_merge':
			return {
				icon: 'separate',
				title: `Separate merge ${text(change.merge_id)}`,
				detail: 'The merged cause comes back as its own cause, with its problems.',
				links: []
			};
		case 'group_causes':
			return {
				icon: 'group',
				title: `Put ${causeWords(many)} in the group ${text(change.name)}`,
				detail: 'A group only changes how the page lists causes, not their order.',
				links: causeLinks(many)
			};
		case 'ungroup_causes':
			return {
				icon: 'ungroup',
				title: `Take ${causeWords(many)} out of ${many.length === 1 ? 'its' : 'their'} group`,
				detail: 'A group only changes how the page lists causes, not their order.',
				links: causeLinks(many)
			};
		default:
			return null;
	}
}

function text(value: unknown): string {
	return typeof value === 'string' ? value : value === undefined ? '' : JSON.stringify(value);
}

function until(value: unknown): string {
	return typeof value === 'string' && value.length > 0 ? `Until ${value}` : 'Until you resume it';
}

/** The closed set of steers Wright may propose, as the card that sits under its reply. */
export function describeSteer(change: SteerChange): SteerView {
	const kind = text(change.type ?? change.kind ?? change.action);
	return causeSteer(kind, change) ?? { ...describeRemedySteer(kind, change), links: [] };
}

function describeRemedySteer(kind: string, change: SteerChange): Omit<SteerView, 'links'> {
	switch (kind) {
		case 'pause_remedy':
			return {
				icon: 'pause',
				title: `Paused: ${remedyTitle(text(change.name))}`,
				detail: until(change.until)
			};
		case 'resume_remedy':
			return {
				icon: 'resume',
				title: `Resumed: ${remedyTitle(text(change.name))}`,
				detail: 'Back on.'
			};
		case 'open_problem':
			return {
				icon: 'open',
				title: `Opened: ${problemTitle(text(change.check))}`,
				detail: text(change.resource)
			};
		case 'set_engineer_limit':
			return {
				icon: 'limit',
				title: `Limit changed: ${humanise(text(change.field))}`,
				detail: `Now ${text(change.value)}`
			};
		case 'skip_problem':
			return {
				icon: 'skip',
				title: `Skipped: problem ${text(change.id)}`,
				detail: until(change.until)
			};
		default:
			return { icon: 'other', title: 'Change made', detail: JSON.stringify(change) };
	}
}

export const MESSAGE_LINK_LABEL: Record<WrightMessage['links'][number]['kind'], string> = {
	problem: 'Problem',
	episode: 'Episode',
	action: 'Action',
	finding: 'Finding',
	repair: 'Repair'
};

/** Chips for the evidence a reply links to. Problems link to their row on this page. */
export function messageLinks(message: WrightMessage): WrightLink[] {
	return message.links.map((link) => {
		const text = `${MESSAGE_LINK_LABEL[link.kind]} ${link.id}`;
		switch (link.kind) {
			case 'problem':
				return { kind: 'problem', text, href: `#problem-${link.id}` };
			case 'action':
				return { kind: 'action', text, href: `#action-${link.id}` };
			case 'repair':
				return { kind: 'fix', text, href: `#repair-${link.id}` };
			case 'finding':
				return { kind: 'evidence', text, href: `#finding-${link.id}` };
			default:
				return { kind: 'evidence', text };
		}
	});
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

function dayStart(date: Date): number {
	return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

export function clockTime(iso: string): string {
	const date = new Date(iso);
	if (Number.isNaN(date.getTime())) return '—';
	return `${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
}

/** `Today`, `Yesterday`, or `15 Oct` (with the year once it is not this one). */
export function dayLabel(iso: string, now: number = Date.now()): string {
	const date = new Date(iso);
	if (Number.isNaN(date.getTime())) return '—';
	const days = Math.round((dayStart(new Date(now)) - dayStart(date)) / 86_400_000);
	if (days === 0) return 'Today';
	if (days === 1) return 'Yesterday';
	const base = `${date.getDate()} ${MONTHS[date.getMonth()]}`;
	return date.getFullYear() === new Date(now).getFullYear()
		? base
		: `${base} ${date.getFullYear()}`;
}

export function dayAndTime(iso: string, now: number = Date.now()): string {
	return `${dayLabel(iso, now)} ${clockTime(iso)}`;
}

/** `dayAndTime` for the middle of a line: "opened today 02:55", not "opened Today 02:55". */
export function dayAndTimeInline(iso: string, now: number = Date.now()): string {
	return dayAndTime(iso, now).replace(/^(Today|Yesterday)/, (word) => word.toLowerCase());
}

export function groupByDay<T>(
	rows: T[],
	at: (row: T) => string,
	now: number = Date.now()
): { day: string; rows: T[] }[] {
	const groups: { day: string; rows: T[] }[] = [];
	for (const row of rows) {
		const day = dayLabel(at(row), now);
		const last = groups.at(-1);
		if (last !== undefined && last.day === day) last.rows.push(row);
		else groups.push({ day, rows: [row] });
	}
	return groups;
}

export interface EvidenceRef {
	text: string;
	href?: string;
	external?: boolean;
}

/** Code in backticks, on one line. The first form is a quoted message with code of its own (`needs `slug``). */
const CODE_RE = /(`[^`\s][^`\n]*\s`[^`\s]+`[^`\s]*`|`[^`\n]+`)/;

/** Text cut where its code in backticks starts and ends. Every character stays, in order: evidence is not markdown. */
export function splitCode(text: string): { text: string; code: boolean }[] {
	return text
		.split(CODE_RE)
		.map((part, i) => ({ text: part, code: i % 2 === 1 }))
		.filter((part) => part.text !== '');
}

/** Where a piece of a finding's evidence lives: a session, a request or another problem link; the rest are labels. */
export function findingEvidenceRef(kind: string, ref: string): EvidenceRef {
	const text = `${humanise(kind)} ${ref}`;
	switch (kind) {
		case 'session':
			return { text, href: `/sessions/${ref}` };
		case 'request':
			return { text, href: `/api/requests/${ref}`, external: true };
		case 'problem':
			return { text, href: `#problem-${ref}` };
		default:
			return { text };
	}
}

/**
 * The state more than half of a list's rows are in. A row in that state carries no badge, since
 * the section's own count names it once; only the rows that differ are marked.
 */
export function commonState<T extends string>(states: readonly T[]): T | null {
	const counts = new Map<T, number>();
	for (const s of states) counts.set(s, (counts.get(s) ?? 0) + 1);
	for (const [state, n] of counts) if (n * 2 > states.length) return state;
	return null;
}

export const GITHUB_COMMIT = 'https://github.com/temet-ai/mike/commit/';

export interface FollowupBadge {
	label: string;
	variant: 'chip-active' | 'chip-muted' | 'chip-warning' | 'chip-analyzed';
}

const FOLLOWUP_BADGE: Record<FollowupState, FollowupBadge> = {
	open: { label: 'Not filed', variant: 'chip-muted' },
	filed: { label: 'Filed', variant: 'chip-analyzed' },
	handed_off: { label: 'Being fixed', variant: 'chip-analyzed' },
	fixed: { label: 'Fixed', variant: 'chip-active' },
	dropped: { label: 'Dropped', variant: 'chip-muted' },
	stuck: { label: 'Stuck', variant: 'chip-warning' }
};

export function followupBadge(state: FollowupState): FollowupBadge {
	return FOLLOWUP_BADGE[state] ?? { label: humanise(state), variant: 'chip-muted' };
}

const FOLLOWUP_KIND: Record<FollowupKind, string> = {
	check_tuning: 'Check tuning',
	code_defect: 'Code bug',
	hardening: 'Hardening',
	root_cause: 'Why it keeps happening'
};

export function followupKind(kind: FollowupKind): string {
	return FOLLOWUP_KIND[kind] ?? humanise(kind);
}

/** The operator's choices for the Show control, in the order the page lists them. */
export const FOLLOWUP_FILTERS: { value: 'all' | FollowupState; label: string }[] = [
	{ value: 'all', label: 'All' },
	{ value: 'stuck', label: 'Stuck' },
	{ value: 'handed_off', label: 'Being fixed' },
	{ value: 'filed', label: 'Filed' },
	{ value: 'open', label: 'Not filed' },
	{ value: 'fixed', label: 'Fixed' },
	{ value: 'dropped', label: 'Dropped' }
];

/** "Kind · check · owned by part": the part is left out when the follow-up names none. */
export function followupMeta(f: WrightFollowup): string {
	const parts = [followupKind(f.kind)];
	if (f.check_name) parts.push(problemTitle(f.check_name));
	if (f.owning_part) parts.push(`owned by ${f.owning_part}`);
	return parts.join(' · ');
}

function when(iso: string | null): string {
	return iso === null ? '' : ` ${dayAndTimeInline(iso)}`;
}

/** "attempt 2 of 3" once the limit is known, "attempt 2" until then. */
export function attemptText(attempts: number, limits: FollowupLimits | null): string {
	return limits === null ? `attempt ${attempts}` : `attempt ${attempts} of ${limits.max_attempts}`;
}

/** The machine the fix was handed to, by name or short uuid; null when no machine is known. */
export function fixerMachine(f: WrightFollowup): string | null {
	if (f.fixer_machine_name === null && f.fixer_machine_uuid === null) return null;
	return machineLabel(f.fixer_machine_name, f.fixer_machine_uuid);
}

/** What the row says its state is, in one sentence. */
export function followupLine(f: WrightFollowup, limits: FollowupLimits | null = null): string {
	switch (f.state) {
		case 'open':
			return 'No issue yet.';
		case 'filed':
			return `Issue #${f.issue_number ?? '?'} is open. No session has picked it up.`;
		case 'handed_off':
			return `${fixerMachine(f) ?? 'A session'}, ${attemptText(f.attempts, limits)}${
				f.handed_off_at === null ? '' : `, since ${dayAndTimeInline(f.handed_off_at)}`
			}.`;
		case 'fixed':
			return `Closed${when(f.closed_at)}.`;
		case 'dropped':
			return `Closed${when(f.closed_at)}${f.closed_reason ? `: ${humanise(f.closed_reason)}` : ''}.`;
		case 'stuck': {
			const ended = `${f.attempts} ${f.attempts === 1 ? 'session' : 'sessions'} ended without a fix.`;
			const noIssue = f.issue_url === null ? ' No issue was filed.' : '';
			return `${ended} Wright has stopped trying.${noIssue}`;
		}
		default:
			return humanise(f.state);
	}
}

/** When Wright files the next issue: its daily cap, and the wait while its fixer has a full queue. */
function filingRule({ daily_filed, daily_handoffs }: FollowupLimits): string {
	const cap = `It files at most ${daily_filed} a day`;
	if (daily_filed <= 0 || daily_handoffs <= 0) return `${cap}.`;
	const queue = daily_handoffs === 1 ? 'an issue waits' : `${daily_handoffs} or more issues wait`;
	return `${cap}, and none while ${queue} for a fixer.`;
}

/** The plain meaning of a state, for the badge's tooltip; the daily limits are named once known. */
export function followupTooltip(
	state: FollowupState,
	limits: FollowupLimits | null = null
): string {
	switch (state) {
		case 'open':
			return `Wright wrote this down and has not opened an issue for it.${
				limits === null ? '' : ` ${filingRule(limits)}`
			}`;
		case 'filed':
			return `Wright opened the issue and is waiting for a quiet machine to start a session on it.${
				limits === null ? '' : ` It starts at most ${limits.daily_handoffs} a day.`
			}`;
		case 'handed_off':
			return 'A session is working on the issue. Wright marks it fixed when the issue closes or its pull request merges.';
		case 'fixed':
			return 'The issue closed or its pull request merged.';
		case 'dropped':
			return 'The GitHub issue was closed as not planned, by the fixer session or by anyone.';
		case 'stuck':
			return 'Sessions tried this and none finished it. Wright has stopped. Read the issue and decide.';
		default:
			return humanise(state);
	}
}
