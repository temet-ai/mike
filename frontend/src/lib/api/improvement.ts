import { ApiError } from '$lib/api';
import { resolve } from '$app/paths';
import type { ResolvedPathname } from '$app/types';
import { getLlmSpend } from '$lib/api/llmSpend';

/**
 * Client for the "What the judge did" area: lesson candidates the judge's corrections produced,
 * the unified action feed, the corrected-share trend, and the judge's own running cost.
 * See artifacts/2026-09-29/judgement-at-work/PLAN.md §2.4 and design-spec.md §4.
 */

export type LessonKind = 'correction' | 'convention' | 'warning' | 'preference';
export type LessonSource = 'judge' | 'directive' | 'carry';
export type RejectReason = 'not_a_correction' | 'too_specific' | 'wrong' | 'other';

export interface LessonCandidate {
	id: number;
	text: string;
	kind: LessonKind;
	source: LessonSource;
	evidenceCount: number;
	/** How many of `evidenceCount` are a session's own finds, not the operator's corrections. */
	findCount?: number;
	/** What a session found it had left out, when that is where the lesson came from. */
	foundMissing?: string | null;
	correctingQuote: string;
	createdAt: string;
	sessionTitle: string;
	sessionHref: ResolvedPathname;
	turnHref: ResolvedPathname;
	projectPath: string | null;
	askText: string;
}

export interface LessonCandidatesResponse {
	candidates: LessonCandidate[];
}

export interface EvidenceCorrection {
	turnHref: ResolvedPathname;
	sessionTitle: string;
	createdAt: string;
	correctingQuote: string;
}

/** `find`: a session's own; `correction`: the operator's; `turn`: the turn a directive was said in. */
export type CaseKind = 'find' | 'correction' | 'turn';

/** One turn that a finding or a lesson rests on. Every text is whole; null is not stored any more. */
export interface SessionCase {
	kind: CaseKind;
	turn_id: number;
	session_id: string;
	session_title: string | null;
	project_path: string | null;
	at: string;
	asks: string | null;
	/** What the session said when the turn ended. */
	answer: string | null;
	/** What the session found missing, or the operator's correction. */
	said: string | null;
}

export type EffectResult =
	| { status: 'not_computed' }
	| {
			status: 'not_enough_data';
			n: number;
			nBefore: number;
			nAfter: number;
			readPoint: number;
	  }
	| {
			status: 'measured';
			before: { sharePct: number; n: number; windowDays: number };
			after: { sharePct: number; n: number; windowDays: number };
			readPoint: number;
			ciLowPct: number;
			ciHighPct: number;
			verdict: 'fewer_corrections' | 'no_change_seen';
	  };

export interface LessonDetail {
	id: number;
	text: string;
	kind: LessonKind;
	source: LessonSource;
	stage: 'raw' | 'daily' | 'long_term' | 'archived';
	projectPath: string | null;
	createdAt: string;
	/** How many sessions' own finds are behind it, sent or not. */
	findCount: number;
	/** How many of the operator's corrections are behind it, sent or not. */
	correctionCount: number;
	/** Every turn behind the lesson, the fullest answer first, then the newest. */
	cases: SessionCase[];
	/** How many older cases the route did not send. */
	casesLeftOut: number;
	judgeRationale: string;
	similarCorrections: EvidenceCorrection[];
	sessionCount: number;
	wentLiveAt: string | null;
	approvedBy: 'operator' | 'judge' | null;
	archivedAt: string | null;
	archivedReason: string | null;
	effect: EffectResult | null;
	/** Judged turns needed before and after the lesson went live for `effect` to be measured. */
	measuredFrom: number;
	/** How many days before and after those turns are taken from. */
	measuredDays: number;
	outcomes: LessonOutcomeCounts;
	retirement: LessonRetirement | null;
}

/** Overnight verdicts on the sessions this lesson was supplied to, one per session. */
export interface LessonOutcomeCounts {
	judged: number;
	used: number;
	correctedAnyway: number;
	ignored: number;
}

/** Why a lesson stopped being supplied; it stays searchable either way. */
export interface LessonRetirement {
	kind: 'outcome' | 'superseded';
	reason: string;
	retiredAt: string;
	byLessonId: number | null;
}

export interface ActionEffectItem {
	kind: 'lesson' | 'directive';
	id: number;
	label: string;
	/** The project the lesson is for; null for every project. */
	projectPath: string | null;
	decidedAt: string;
	href: ResolvedPathname;
	effect: EffectResult;
}

export interface ActionsFeedResponse {
	actions: ActionEffectItem[];
}

/**
 * One week of the corrected share, counted exactly as the Judge page's label alarm counts it
 * (`eval_metrics/sql_label_mix.rs`): every real turn the judge labelled in the 7 days before
 * `weekEnd` (midnight UTC), all projects, replied or not.
 */
export interface TrendPoint {
	weekEnd: string;
	k: number;
	n: number;
	/** The judges that wrote this week's labels, most labels first, in plain words. */
	judges: TrendJudge[];
	/** Main judges (≥10% of the week's labels) that were not main judges the labelled week before. */
	judgesStarted: string[];
	/** Main judges of the labelled week before that are no longer main judges this week. */
	judgesStopped: string[];
}

export interface TrendJudge {
	name: string;
	count: number;
}

export interface TrendMarker {
	date: string;
	label: string;
	href: ResolvedPathname;
}

export interface TrendResponse {
	weekly: TrendPoint[];
	markers: TrendMarker[];
}

export interface ImprovementSummary {
	lessonCandidateCount: number;
	openProposalCount: number;
	week: {
		lessonsApproved: number;
		lessonsRejected: number;
		proposalsDecided: number;
		proposalsApproved: number;
		proposalsRejected: number;
	};
}

async function send<T>(method: string, path: string, body?: unknown): Promise<T> {
	const res = await fetch(path, {
		method,
		headers: { accept: 'application/json', 'content-type': 'application/json' },
		body: body === undefined ? undefined : JSON.stringify(body)
	});
	if (!res.ok) {
		let message = `${method} ${path} failed: ${res.status} ${res.statusText}`;
		try {
			const parsed = (await res.json()) as { error?: string };
			if (parsed.error) message = parsed.error;
		} catch {
			message = `${method} ${path} failed: ${res.status}`;
		}
		throw new ApiError(message, res.status, path);
	}
	return (await res.json()) as T;
}

// --- Wire DTOs (snake_case, as returned by crates/mike/src/api/improvement/*.rs) and their
// mapping into the camelCase view types above. Confirmed against P1/P2/P3's own field lists in
// the run thread for fleet-judgement-at-work-541ce7e3 (2026-09-28); still-missing fields on the
// lesson-detail row (judge rationale, similar/reinforcing corrections, injection count, went-live
// date, effect) are called out at getLessonDetail below and render as this area's existing empty
// states, not as fabricated data.

interface LessonCandidateRowDto {
	id: number;
	project_id: number | null;
	project_path: string | null;
	kind: LessonKind;
	text: string;
	source: LessonSource;
	stage: string;
	source_turn_id: number | null;
	created_at: string;
	evidence_count: number;
	find_count?: number;
	session_uuid: string | null;
	session_title: string | null;
	turn_closed_at: string | null;
	user_prompt: string | null;
	final_assistant_text: string | null;
	correcting_message: string | null;
	found_missing?: string | null;
	retired_at?: string | null;
	retired_kind?: string | null;
	retired_reason?: string | null;
	retired_by_lesson_id?: number | null;
}

/** A session's page; the session list when the row names no session. */
function sessionHrefFor(sessionUuid: string | null): ResolvedPathname {
	return sessionUuid
		? resolve(`sessions/${encodeURIComponent(sessionUuid)}` as `sessions/${string}`)
		: resolve('/sessions');
}

function turnHrefFor(sessionUuid: string | null, turnId: number | null): ResolvedPathname {
	if (!sessionUuid || turnId === null) return sessionHrefFor(sessionUuid);
	return resolve(
		`sessions/${encodeURIComponent(sessionUuid)}?request=${turnId}` as `sessions/${string}?${string}`
	);
}

function lessonHref(id: number | string): ResolvedPathname {
	return resolve(`sessions/improvement/lessons/${id}` as `sessions/improvement/lessons/${string}`);
}

function toLessonCandidate(dto: LessonCandidateRowDto): LessonCandidate {
	return {
		id: dto.id,
		text: dto.text,
		kind: dto.kind,
		source: dto.source,
		evidenceCount: dto.evidence_count,
		findCount: dto.find_count ?? 0,
		foundMissing: dto.found_missing ?? null,
		correctingQuote: dto.correcting_message ?? '(the correcting message is no longer available)',
		createdAt: dto.created_at,
		sessionTitle: dto.session_title ?? 'an earlier session',
		sessionHref: sessionHrefFor(dto.session_uuid),
		turnHref: turnHrefFor(dto.session_uuid, dto.source_turn_id),
		projectPath: dto.project_path,
		askText: dto.user_prompt ?? ''
	};
}

export async function listLessonCandidates(): Promise<LessonCandidatesResponse> {
	const dto = await send<{ candidates: LessonCandidateRowDto[] }>(
		'GET',
		'/api/improvement/lessons'
	);
	return { candidates: dto.candidates.map(toLessonCandidate) };
}

const LESSON_STAGES = new Set(['raw', 'daily', 'long_term', 'archived']);

function toLessonStage(stage: string): LessonDetail['stage'] {
	return LESSON_STAGES.has(stage) ? (stage as LessonDetail['stage']) : 'raw';
}

/**
 * `origin_*` fields are only present once `GET /api/improvement/lessons/{id}`'s read-time join
 * (store/persistence/lessons/detail.rs::list_lesson_evidence) has resolved them — a missing or
 * deleted session/turn leaves them null, never assume non-null (P3, land/p3-36d37c30).
 */
interface SimilarCorrectionDto {
	item_id: number;
	similarity: number;
	text: string;
	origin_session_id: number | null;
	origin_turn_id: number | null;
	origin_session_uuid: string | null;
	origin_session_title: string | null;
	origin_turn_closed_at: string | null;
}

interface LessonEvidenceRowDto {
	id: number;
	verdict_id: number;
	operator_turn_id: number;
	reason: string;
	similar: SimilarCorrectionDto[];
	model: string;
	created_at: string;
}

interface LessonInjectionSummaryDto {
	count: number;
	sessions: number;
	first_injected_at: string | null;
	last_injected_at: string | null;
}

interface LessonOutcomeDto {
	judged: number;
	used: number;
	corrected_anyway: number;
	ignored: number;
}

interface LessonDetailDto extends LessonCandidateRowDto {
	cases: SessionCase[];
	cases_left_out: number;
	finds_behind: number;
	corrections_behind: number;
	reinforcements: LessonEvidenceRowDto[];
	injections: LessonInjectionSummaryDto;
	went_live_at: string | null;
	approved_by: string | null;
	archived_at: string | null;
	archived_reason: string | null;
	effect: EffectViewDto | null;
	measured_from: number;
	measured_days: number;
	outcomes?: LessonOutcomeDto;
}

function toLessonRetirement(c: LessonCandidateRowDto): LessonRetirement | null {
	if (!c.retired_at || !c.retired_reason) return null;
	return {
		kind: c.retired_kind === 'superseded' ? 'superseded' : 'outcome',
		reason: c.retired_reason,
		retiredAt: c.retired_at,
		byLessonId: c.retired_by_lesson_id ?? null
	};
}

function toLessonOutcomes(dto: LessonOutcomeDto | undefined): LessonOutcomeCounts {
	return {
		judged: dto?.judged ?? 0,
		used: dto?.used ?? 0,
		correctedAnyway: dto?.corrected_anyway ?? 0,
		ignored: dto?.ignored ?? 0
	};
}

/**
 * `origin_session_uuid`/`origin_turn_id`/`origin_session_title`/`origin_turn_closed_at` are all
 * independently nullable (P3: a missing/deleted session or turn leaves them null) — each falls
 * back honestly (an unlinked "an earlier session", no date) rather than a fabricated link.
 */
function toSimilarCorrection(dto: SimilarCorrectionDto): EvidenceCorrection {
	return {
		turnHref: turnHrefFor(dto.origin_session_uuid, dto.origin_turn_id),
		sessionTitle: dto.origin_session_title ?? 'an earlier session',
		createdAt: dto.origin_turn_closed_at ?? '',
		correctingQuote: dto.text
	};
}

/**
 * One lesson with every turn behind it. The oldest of `reinforcements`, the evidence that founded
 * the lesson, supplies the judge's reason and the similar corrections it read.
 */
export async function getLessonDetail(id: number): Promise<LessonDetail> {
	const dto = await send<{ candidate: LessonDetailDto }>('GET', `/api/improvement/lessons/${id}`);
	const c = dto.candidate;
	const founding = c.reinforcements.at(-1) ?? null;
	return {
		id: c.id,
		text: c.text,
		kind: c.kind,
		source: c.source,
		stage: toLessonStage(c.stage),
		projectPath: c.project_path,
		createdAt: c.created_at,
		findCount: c.finds_behind,
		correctionCount: c.corrections_behind,
		cases: c.cases,
		casesLeftOut: c.cases_left_out,
		judgeRationale: founding?.reason ?? 'Not available yet.',
		similarCorrections: (founding?.similar ?? []).map(toSimilarCorrection),
		sessionCount: c.injections.sessions,
		wentLiveAt: c.went_live_at,
		approvedBy: c.approved_by === 'operator' || c.approved_by === 'judge' ? c.approved_by : null,
		archivedAt: c.archived_at,
		archivedReason: c.archived_reason,
		effect: c.effect ? toEffectResult(c.effect) : null,
		measuredFrom: c.measured_from,
		measuredDays: c.measured_days,
		outcomes: toLessonOutcomes(c.outcomes),
		retirement: toLessonRetirement(c)
	};
}

export function approveLessonCandidate(id: number, text?: string): Promise<unknown> {
	return send('POST', `/api/improvement/lessons/${id}/approve`, text === undefined ? {} : { text });
}

export function rejectLessonCandidate(
	id: number,
	reason: RejectReason,
	note?: string
): Promise<unknown> {
	return send('POST', `/api/improvement/lessons/${id}/reject`, { reason, note });
}

interface PeriodStatsDto {
	label: string;
	k: number;
	n: number;
	share: number;
	window_start: string | null;
	window_end: string | null;
}

type EffectViewDto =
	| { status: 'not_computed' }
	| { status: 'not_enough_data'; n_before: number; n_after: number; read_point: number }
	| {
			status: 'ready';
			read_point?: number;
			diff: number;
			ci_low: number;
			ci_high: number;
			before: PeriodStatsDto;
			after: PeriodStatsDto;
	  };

/** `interval.rs::READ_POINT_N` — not yet echoed on the `ready` branch of the wire response. */
const FALLBACK_READ_POINT = 20;
/** `improvement/effect.rs::EFFECT_WINDOW_DAYS` — used only when a period's own window is null. */
const FALLBACK_WINDOW_DAYS = 14;

function windowDaysOf(period: PeriodStatsDto): number {
	if (!period.window_start || !period.window_end) return FALLBACK_WINDOW_DAYS;
	const start = Date.parse(period.window_start);
	const end = Date.parse(period.window_end);
	if (Number.isNaN(start) || Number.isNaN(end)) return FALLBACK_WINDOW_DAYS;
	return Math.max(1, Math.round((end - start) / 86_400_000));
}

function toEffectResult(dto: EffectViewDto): EffectResult {
	if (dto.status === 'not_computed') return { status: 'not_computed' };
	if (dto.status === 'not_enough_data') {
		return {
			status: 'not_enough_data',
			n: Math.min(dto.n_before, dto.n_after),
			nBefore: dto.n_before,
			nAfter: dto.n_after,
			readPoint: dto.read_point
		};
	}
	const before = {
		sharePct: Math.round(dto.before.share * 100),
		n: dto.before.n,
		windowDays: windowDaysOf(dto.before)
	};
	const after = {
		sharePct: Math.round(dto.after.share * 100),
		n: dto.after.n,
		windowDays: windowDaysOf(dto.after)
	};
	return {
		status: 'measured',
		before,
		after,
		readPoint: dto.read_point ?? FALLBACK_READ_POINT,
		ciLowPct: Math.round(dto.ci_low * 100),
		ciHighPct: Math.round(dto.ci_high * 100),
		verdict: dto.ci_high < 0 ? 'fewer_corrections' : 'no_change_seen'
	};
}

interface ActionFeedItemDto {
	kind: 'lesson';
	id: number;
	text: string;
	stage: string;
	source: string;
	created_at: string;
	project: string | null;
	effect: EffectViewDto;
}

function toActionEffectItem(dto: ActionFeedItemDto): ActionEffectItem {
	return {
		kind: 'lesson',
		id: dto.id,
		label: `A lesson: ${dto.text}`,
		projectPath: dto.project,
		decidedAt: dto.created_at,
		href: lessonHref(dto.id),
		effect: toEffectResult(dto.effect)
	};
}

export async function listActionEffects(
	params: { since?: string; project?: string } = {}
): Promise<ActionsFeedResponse> {
	const qs = new URLSearchParams();
	if (params.since) qs.set('since', params.since);
	if (params.project) qs.set('project', params.project);
	const query = qs.toString();
	const dto = await send<{ actions: ActionFeedItemDto[] }>(
		'GET',
		`/api/improvement/actions${query ? `?${query}` : ''}`
	);
	return { actions: dto.actions.map(toActionEffectItem) };
}

export interface TrendJudgeDto {
	label: string | null;
	bundle_id: number | null;
	count: number;
}

export interface TrendPointDto {
	week_end: string;
	k: number;
	n: number;
	judges: TrendJudgeDto[];
}

/** A judge that wrote at least this share of a week's labels counts as one of its main judges. */
const MAIN_JUDGE_SHARE = 0.1;

/** `bundle:14` → "configuration 14"; `legacy:<model>:<rubric>` → the model; unknown → null. */
export function judgeName(dto: TrendJudgeDto): string | null {
	if (dto.bundle_id !== null) return `configuration ${dto.bundle_id}`;
	const label = dto.label ?? '';
	if (label.startsWith('bundle:')) return `configuration ${label.replace('bundle:', '')}`;
	if (label.startsWith('legacy:')) {
		const model = label.split(':')[1] ?? 'none';
		return model === 'none' || model === '' ? null : model;
	}
	return label === '' ? null : label;
}

function judgesOf(dto: TrendPointDto): TrendJudge[] {
	const byName = new Map<string, number>();
	for (const j of dto.judges) {
		const name = judgeName(j);
		if (name !== null) byName.set(name, (byName.get(name) ?? 0) + j.count);
	}
	return [...byName.entries()]
		.map(([name, count]) => ({ name, count }))
		.sort((a, b) => b.count - a.count);
}

function mainJudges(judges: TrendJudge[], n: number): string[] {
	return judges.filter((j) => j.count / n >= MAIN_JUDGE_SHARE).map((j) => j.name);
}

export function toTrendPoints(dtos: TrendPointDto[]): TrendPoint[] {
	let previous: string[] | null = null;
	return dtos.map((dto) => {
		const judges = judgesOf(dto);
		const main = dto.n > 0 ? mainJudges(judges, dto.n) : null;
		const before = previous;
		const judgesStarted = main && before ? main.filter((j) => !before.includes(j)) : [];
		const judgesStopped = main && before ? before.filter((j) => !main.includes(j)) : [];
		if (main !== null) previous = main;
		return { weekEnd: dto.week_end, k: dto.k, n: dto.n, judges, judgesStarted, judgesStopped };
	});
}

interface ChangeLogRowDto {
	id: number;
	changed_at: string;
	subject_kind: string;
	subject_key: string;
	op: string;
	new_value: { stage?: string } | null;
}

function markerLabel(row: ChangeLogRowDto): string {
	const kind = row.subject_kind === 'lesson_decision' ? 'lesson' : 'directive';
	const stage = row.new_value?.stage;
	if (stage === 'daily' || stage === 'long_term') return `A ${kind} was approved`;
	if (stage === 'archived') return `A ${kind} was rejected`;
	return `A ${kind} was decided`;
}

function markerHref(row: ChangeLogRowDto): ResolvedPathname {
	return row.subject_kind === 'lesson_decision'
		? lessonHref(row.subject_key)
		: resolve('/sessions/improvement');
}

function toTrendMarker(row: ChangeLogRowDto): TrendMarker {
	return { date: row.changed_at, label: markerLabel(row), href: markerHref(row) };
}

export async function getCorrectionTrend(params: { weeks?: number } = {}): Promise<TrendResponse> {
	const qs = new URLSearchParams();
	qs.set('weeks', String(params.weeks ?? 8));
	const dto = await send<{ points: TrendPointDto[]; markers: ChangeLogRowDto[] }>(
		'GET',
		`/api/improvement/trend?${qs.toString()}`
	);
	return {
		weekly: toTrendPoints(dto.points),
		markers: dto.markers.map(toTrendMarker)
	};
}

/** One thing the operator said, in full, as captured. */
export interface RepeatItem {
	turn_id: number;
	session_id: string;
	at: string;
	project_path: string;
	text: string;
	/** The end of the answer a go-ahead ("yes, do it") was given to. Absent on every other message. */
	said_before?: string;
}

/** A group of messages that ask for the same thing. `weekly` lines up with `week_starts`. */
export interface RepeatGroup {
	id: number;
	n: number;
	first_at: string;
	last_at: string;
	/** The paths of the projects the messages were said in. */
	projects: string[];
	weekly: number[];
	live: boolean;
	items: RepeatItem[];
}

export interface RepeatsResponse {
	weeks: number;
	threshold: number;
	min_count: number;
	turns: number;
	computed_at: string;
	week_starts: string[];
	groups: RepeatGroup[];
}

export async function getRepeats(params: { weeks?: number } = {}): Promise<RepeatsResponse> {
	const qs = new URLSearchParams();
	qs.set('weeks', String(params.weeks ?? 12));
	return send<RepeatsResponse>('GET', `/api/improvement/repeats?${qs.toString()}`);
}

export interface FinishCheckWeek {
	week_start: string;
	checks: number;
	finds: number;
}

export interface FinishCheckProject {
	project_id: number;
	project_path: string;
	checks: number;
	finds: number;
}

/** One check in which a session found it had left something out, both texts whole. */
export interface LeftOutFind {
	turn_id: number;
	session_id: string;
	session_title: string | null;
	project_id: number;
	project_path: string;
	at: string;
	asks: string;
	missing: string;
}

export interface FinishChecksResponse {
	days: number;
	since: string;
	until: string;
	checks: number;
	finds: number;
	/** Oldest first; the last one is the seven days that end today. */
	weeks: FinishCheckWeek[];
	projects: FinishCheckProject[];
	/** Newest first. */
	found: LeftOutFind[];
	next_before: number | null;
}

export async function getFinishChecks(
	params: { days?: number; before?: number } = {}
): Promise<FinishChecksResponse> {
	const qs = new URLSearchParams();
	qs.set('days', String(params.days ?? 84));
	if (params.before !== undefined) qs.set('before', String(params.before));
	return send<FinishChecksResponse>('GET', `/api/improvement/finish-checks?${qs.toString()}`);
}

interface SummaryViewDto {
	candidates_waiting: number;
	directive_proposals_waiting: number;
	lessons_approved_7d: number;
	lessons_rejected_7d: number;
	proposals_decided_7d: number;
	proposals_approved_7d: number;
	proposals_rejected_7d: number;
}

function toImprovementSummary(dto: SummaryViewDto): ImprovementSummary {
	return {
		lessonCandidateCount: dto.candidates_waiting,
		openProposalCount: dto.directive_proposals_waiting,
		week: {
			lessonsApproved: dto.lessons_approved_7d,
			lessonsRejected: dto.lessons_rejected_7d,
			proposalsDecided: dto.proposals_decided_7d,
			proposalsApproved: dto.proposals_approved_7d,
			proposalsRejected: dto.proposals_rejected_7d
		}
	};
}

export async function getImprovementSummary(): Promise<ImprovementSummary> {
	const dto = await send<SummaryViewDto>('GET', '/api/improvement/summary');
	return toImprovementSummary(dto);
}

export function triggerImprovementRollup(): Promise<unknown> {
	return send('POST', '/api/improvement/rollup');
}

export interface JudgeCost {
	weekUsd: number;
	weekCalls: number;
	monthUsd: number;
	ceilingUsd: number | null;
}

const JUDGE_ROLES = new Set(['judge_worker', 'session_judge']);

/**
 * What the judge itself costs — the by_role rows from the existing LLM spend ledger
 * (`/api/llm/spend`, `$lib/api/llmSpend.ts`), summed over `judge_worker` + `session_judge` for a
 * 7-day and a 30-day window. There is no monthly ceiling setting today (JC21: "the month-level
 * budget is a steerer question"), so `ceilingUsd` is always `null` — a real, resolved fact, not a
 * value this call failed to load.
 */
export async function getJudgeCost(): Promise<JudgeCost> {
	const since7 = new Date(Date.now() - 7 * 24 * 60 * 60 * 1000).toISOString();
	const since30 = new Date(Date.now() - 30 * 24 * 60 * 60 * 1000).toISOString();
	const [week, month] = await Promise.all([
		getLlmSpend({ since: since7 }),
		getLlmSpend({ since: since30 })
	]);
	const sum = (rows: { key: string; cost_usd: number; call_count: number }[]) =>
		rows
			.filter((r) => JUDGE_ROLES.has(r.key))
			.reduce((acc, r) => ({ cost: acc.cost + r.cost_usd, calls: acc.calls + r.call_count }), {
				cost: 0,
				calls: 0
			});
	const weekSum = sum(week.by_role);
	const monthSum = sum(month.by_role);
	return {
		weekUsd: weekSum.cost,
		weekCalls: weekSum.calls,
		monthUsd: monthSum.cost,
		ceilingUsd: null
	};
}
