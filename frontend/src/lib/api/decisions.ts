import { ApiError } from '$lib/api';
import { cachedGet, invalidateApiCache } from '$lib/stores/cache/apiCache.svelte';

export type DecisionMode = 'off' | 'shadow' | 'on';

export interface DecisionLayer {
	on: boolean;
	reason: string | null;
}

export interface Share {
	right: number;
	total: number;
}

export type LabelWriter =
	'operator' | 'git' | 'session' | 'code' | 'claude' | 'jev' | 'our_model' | 'mixed' | 'unknown';

/** What one answerer did at a point in one week. `week` is the Monday, as a plain date. */
export interface AnswererWeek {
	answerer: string;
	week: string;
	calls: number;
	latency_p50_ms: number | null;
	writers: Partial<Record<LabelWriter, number>>;
	checked: number;
	checked_right: number;
	labelled: number;
	labelled_right: number;
	unsure: number;
	unsure_right: number;
	/** Answers Claude gave the same or a different answer to. Absent from a server older than the split. */
	claude?: Share;
	/** Answers a later event spoke for or against. Absent from a server older than the split. */
	events?: Share;
}

/**
 * What the decision model or the local model answered in one week to whether a turn was corrected, over the turns
 * both answered. `week` is the Monday, as a plain date.
 */
export interface LocalAnswerWeek {
	answerer: string;
	week: string;
	answered: number;
	/** Turns whose verdict took this answer. Absent from a server older than the first move. */
	decided?: number;
	latency_p50_ms: number | null;
	checked: number;
	checked_right: number;
	unsure: number;
	unsure_right: number;
}

/** Part of a point's answer handed from one answerer to another. The figures are all there or all null. */
export interface DecisionMove {
	part: string;
	from_answerer: string;
	to_answerer: string;
	labels: number | null;
	from_right: number | null;
	to_right: number | null;
	difference_low: number | null;
	difference_high: number | null;
	source: string;
	moved_at: string;
	/** False once somebody else decides this part again. */
	in_force: boolean;
	/** Who decides this part now. Absent from a server that knew only Jev. */
	decided_by?: string;
	/** Gives the part back to an answerer an earlier move took it from. */
	reverses?: boolean;
}

/** Lessons the decision model held back that were sent anyway in one week. */
export interface LessonHoldsWeek {
	week: string;
	let_through: number;
	judged: number;
	right: number;
}

export interface DecisionPointRow {
	point: string;
	/** Null for a retired name, which only an older server sends. */
	label: string | null;
	area: string;
	mode: string;
	mode_source: string;
	/** Absent from a server older than the weekly figures, as are `weeks` and `lesson_holds`. */
	weekly?: AnswererWeek[];
	/** Absent from a server older than the local answers, and empty where no local model answered. */
	local_answers?: LocalAnswerWeek[];
	/** The newest move of each part. Absent from a server older than the first move. */
	moves?: DecisionMove[];
}

export interface DecisionsCalibration {
	layer: DecisionLayer;
	window_days: number;
	weeks?: string[];
	lesson_holds?: LessonHoldsWeek[];
	points: DecisionPointRow[];
}

export type WindowDays = 1 | 7 | 28;
export type PointState = 'learned' | 'rule' | 'inactive' | 'unresolved';
export type EvidenceGroup = 'proven' | 'partial' | 'agreement' | 'unknown';

export interface PointVolume {
	/** Null while nothing is recorded for this point yet. */
	eligible: number | null;
	asked: number;
	answered: number;
	applied: number;
	timeouts: number;
	errors: number;
	refused: number;
	/** Settled by a rule in code, so never asked and never listed. */
	by_rule: number;
	/** Answered from an earlier equal question. */
	reused: number;
	/** Decided by a learned model without a call, so not part of `asked`. */
	by_fit?: number;
	/** Rows that did not reach the database: the counts are short by up to this. */
	lost: number;
	bypassed: { reason: string; count: number }[];
}

export interface PointSummary {
	point: string;
	label: string;
	area: string;
	lane: 'waited' | 'soon' | 'background';
	variants: string[];
	subject: string;
	consumer: string;
	evidence: string;
	fallback: string;
	metric: string;
	state: PointState;
	why: string;
	policy: {
		mode: DecisionMode;
		source: 'setting' | 'fleet';
		in_force: boolean;
		reason: string | null;
		/** Fleets at work that set this point apart. Only fleet points have any. */
		exceptions?: { fleet: string; worker: string | null; mode: 'off' | 'shadow' }[];
	};
	answered_by: {
		kind: 'learned' | 'rule' | 'model';
		name: string;
		question_set: string;
		at: string;
	} | null;
	last_asked_at: string | null;
	last_applied_at: string | null;
	volume: PointVolume;
	/** The present model's calls only, with time-outs and failures. */
	time: {
		calls: number;
		p50_ms: number | null;
		p95_ms: number | null;
		end_to_end_p50_ms: number | null;
		end_to_end_p95_ms: number | null;
	};
	labels: {
		/** Proof: checked against something other than a model. */
		independent: Share;
		/** Clues, which count for or against and are never a share. */
		partial: Share;
		/** Agreement with another model. */
		claude: Share;
		jev: Share;
		silence: number;
		own_model: number;
		unknown: number;
	};
	effects: { recorded: number; delivered: number; failed: number; last_at: string | null };
	learning: {
		examples: number;
		groups: number;
		last_fit_at: string | null;
		last_fit_result: string | null;
		/** Questions with a learned model chosen for them. */
		selected?: number;
		/** Machines that hold it. Null where this is not reported. */
		loaded_on?: number | null;
		/** Answers a learned model gave in the window. */
		served?: number;
		last_served_at?: string | null;
		/** Questions whose chosen model answered in the last 28 days, with the switch on. */
		active: number;
	};
}

export interface PointsReport {
	generated_at: string;
	window_days: number;
	layer: DecisionLayer;
	states: Record<PointState, number>;
	points: PointSummary[];
}

/** A text in a question. Some versions store it in parts: the question or the meaning, and what goes with it. */
export type QuestionText = string | { [part: string]: string | string[] };

export type Question =
	| {
			type: 'noul';
			instructions: QuestionText;
			/** Missing where the question says it all. */
			criteria?: { true: QuestionText; false: QuestionText };
	  }
	| { type: 'choice'; instructions: QuestionText; criteria: Record<string, QuestionText> }
	| { type: 'score'; instructions: QuestionText; criteria: QuestionText[] };

/** Why the text of a stored decision is not shown. Its answers, times and results still are. */
export type TextHeld = 'withdrawn' | 'left_out' | 'sources_not_known';

export interface QuestionVersion {
	question_set: string;
	hash: string;
	last_at: string;
	record_id: number;
	/** Only the types when `text_held` is set. */
	questions: Record<string, Question>;
	text_held?: TextHeld | null;
}

export interface VersionCalls {
	question_set: string;
	model: string;
	calls: number;
	answered: number;
	p50_ms: number | null;
	p95_ms: number | null;
	first_at: string;
	last_at: string;
}

export interface MachineCalls {
	machine: string;
	model: string;
	calls: number;
	answered: number;
	p50_ms: number | null;
	p95_ms: number | null;
	last_at: string;
}

export interface CallFailure {
	outcome: string;
	error: string | null;
	count: number;
	last_at: string;
}

export interface LabelSource {
	group: 'partial' | 'agreement' | 'unknown';
	source: string;
	writer: string;
	whole_point: boolean;
	/** False for a source that labels only cases the judge was unsure about, which the figure above its table leaves out. */
	counted?: boolean;
	right: number;
	wrong: number;
	last_at: string;
}

export interface TrainingSource {
	variant: string;
	axis: string;
	target: string;
	writer: string;
	source: string;
	observes: string | null;
	role: 'fit' | 'test_only';
	examples: number;
	groups: number;
	answered: number;
	answered_right: number;
	/** The same two counts inside the chosen window. They add up to the point's proven cases. */
	window_answered?: number;
	window_answered_right?: number;
	first_at: string;
	last_at: string;
}

export type FitPhase = 'train' | 'calibration' | 'test';

/** One thing a fit is measured by: how much there is of it, and how much it takes. */
export interface Requirement {
	variant: string;
	axis: string;
	phase: FitPhase;
	what: string;
	/** Null before a first fit has counted it. */
	have: number | null;
	/** Null where the fit does not say, because this part was met. */
	want: number | null;
	proof: string | null;
}

/** What a fit got right after learning from a part of its sessions or tasks. Every step has the same test. */
export interface CurveStep {
	/** Share of the training groups, not of the cases. */
	percent: number;
	cases: number;
	groups: number;
	/** The model by itself. Null when nothing could be learned from so few cases; `why` says so. */
	right: number | null;
	tested: number | null;
	/** Separate sessions or tasks in the test. Null from an older fit. */
	tested_groups: number | null;
	/** Test cases that stand for the point. The others are hard or partial. */
	tested_whole: number | null;
	/** Right on the same test if the answer were always the more common one of this step's cases. */
	right_if_same: number | null;
	/** The most any one fixed answer gets on the same test: the bar a model has to beat. */
	best_fixed?: number | null;
	log_loss: number | null;
	why: string | null;
}

/** Test cases that stand for the point, and those that are hard or settle only a part of it. */
export interface TestedOn {
	whole: number;
	part: number;
}

export interface Fit {
	/** Tells fits apart where `id` can repeat, because lessons keep fits of their own. */
	key: string;
	id: number;
	variant: string;
	axis: string;
	at: string;
	manifest: string;
	/** `candidate`: tried beside real prompts, and its answers are not used yet. */
	decision: 'activated' | 'candidate' | 'kept' | 'insufficient';
	/** Why mike does not use this stored model, whatever the decision was. Null when it can. Missing from an older mike. */
	unusable?: string | null;
	reason: string;
	before: Share | null;
	after: Share | null;
	/** Shares: 0.02 is two points. They weigh mistakes by their cost, so they need not match the two shares. */
	gain_low: number | null;
	gain_high: number | null;
	gain?: number | null;
	/** How certain the interval is: 0.95 at the first look at a test, more at later ones. */
	certainty?: number | null;
	train: number | null;
	calibration: number | null;
	test: number | null;
	reserved: number | null;
	/** Smallest part first. Empty for a fit that ran none and for lesson models. Missing from an older mike. */
	curve?: CurveStep[];
	tested_on?: TestedOn | null;
	/** What this fit was measured by. */
	requirements?: Requirement[];
	windows: { from?: string; calibration_from?: string; test_from?: string; to?: string } | null;
	counts: unknown;
	metrics: unknown;
	policy: unknown;
	artifact_id: number | null;
	compared_with: number | null;
	code_version: string | null;
}

export type ActivationCause =
	'better' | 'faster' | 'worse_in_use' | 'unreadable' | 'evidence_withdrawn' | 'by_hand';

export type LoadStatus = 'loaded' | 'corrupt' | 'too_new' | 'stopped';

export interface Activation {
	key: string;
	id: number;
	variant: string;
	axis: string;
	artifact_id: number | null;
	previous_id: number | null;
	cause: ActivationCause;
	reason: string;
	run_id: number | null;
	at: string;
	digest: string | null;
	in_force: boolean;
}

/** A learned model chosen for a question. That says nothing of whether a machine holds it or it answers. */
export interface SelectedModel {
	variant: string;
	axis: string;
	model: number;
	digest: string | null;
	since: string;
	reason: string;
	kind: 'shared' | 'lessons';
}

/** What one machine holds for a question, and what a learned model answered on it. */
export interface MachineUse {
	machine: string;
	variant: string;
	axis: string;
	/** Null for a kind of model that machines do not report. */
	loaded: LoadStatus | null;
	loaded_model: number | null;
	loaded_at: string | null;
	error: string | null;
	served: number;
	served_model: number | null;
	last_served_at: string | null;
}

export interface LearnedModels {
	/** The setting "Models fitted on what happened". */
	switched_on: boolean;
	selected: SelectedModel[];
	machines: MachineUse[];
	/** The mike that answers this page, and the lesson model it holds. */
	here: { machine: string | null; lesson_model: number | null } | null;
}

export type ReviewCause =
	| 'wrong_subject'
	| 'missing_candidate'
	| 'missing_evidence'
	| 'stale_state'
	| 'truncation'
	| 'wording'
	| 'invalid_options'
	| 'model_error'
	| 'threshold'
	| 'composition'
	| 'late_delivery'
	| 'consumer_ignored_result'
	| 'incorrect_label'
	| 'unknown';

export interface Review {
	record_id: number;
	question_key: string;
	axis: string;
	state: 'settled' | 'excluded';
	value: string;
	answered: string | null;
	cause: string;
	remedy: string | null;
	at: string;
	/** Always true: the page shows mike's answer, so no review may train a model. */
	assisted: true;
	reviewer: string | null;
	checked_after: number;
	right_after: number;
}

/** Exactly one of `corrected` and `excluded` is sent. */
export interface ReviewBody {
	question_key: string;
	corrected?: string;
	excluded?: string;
	cause: ReviewCause;
	remedy?: string;
}

/** How a machine kept the time a session waits for its lessons, over its last 100 prompts in the window. */
export interface PromptTimes {
	machine: string;
	prompts: number;
	/** Whole prompts within 600 ms. */
	in_time: number;
	half_reported: number;
	skipped: number;
	/** Calls after a tool step, counted apart from prompts. */
	at_step?: boolean;
	lessons_in_time: number;
	p50_ms: number | null;
	p95_ms: number | null;
	last_at: string;
}

export interface PointDetail extends PointSummary {
	window_days: number;
	layer: DecisionLayer;
	answering_since: string | null;
	/** The model that answered before the present one, over its last 28 days. */
	earlier?: {
		model: string;
		calls: number;
		p50_ms: number | null;
		p95_ms: number | null;
		last_at: string;
	} | null;
	/** Of `lesson_supply` only. */
	prompt_times?: PromptTimes[];
	questions: QuestionVersion[];
	versions: VersionCalls[];
	machines: MachineCalls[];
	failures: CallFailure[];
	uses: {
		consumer: string;
		action: string;
		recorded: number;
		delivered: number;
		not_delivered: number;
		overridden: number;
		last_at: string;
	}[];
	label_sources: LabelSource[];
	training: TrainingSource[];
	sources: {
		axis: string;
		source: string;
		version: number;
		writer: string;
		role: 'fit' | 'test_only' | 'review';
		observes: string;
		reason: string;
	}[];
	/** Of the newest fit of each question, or the terms of a first one. */
	needs: Requirement[];
	fits: Fit[];
	activations: Activation[];
	learned: LearnedModels;
	moves: DecisionMove[];
	reviews: Review[];
}

export type RecordShow = 'all' | 'wrong' | 'failed' | 'unlabelled';

export interface RecordLine {
	id: number;
	at: string;
	mode: string;
	question_set: string;
	model: string;
	outcome: string;
	error: string | null;
	answer: string | null;
	probability: number | null;
	question_count: number;
	applied: string | null;
	latency_ms: number | null;
	machine: string | null;
	session: { uuid: string; title: string | null } | null;
	request_id: number | null;
	operator_turn_id: number | null;
	evidence: {
		group: EvidenceGroup;
		verdict: 'right' | 'wrong';
		writer: string;
		source: string;
	} | null;
}

export interface RecordPage {
	records: RecordLine[];
	next_before: number | null;
}

export type AnswerMethod = 'local_model' | 'learned' | 'rule' | 'outside_model';

export interface RecordUse {
	consumer: string;
	action: string;
	destination: string | null;
	status: 'intended' | 'no_action' | 'delivered' | 'not_delivered';
	receipt: string | null;
	delivered_at: string | null;
	failure: string | null;
}

export interface RecordItem {
	question_key: string;
	item: string;
	model_answer: string | null;
	probability: number | null;
	used: string | null;
	method: AnswerMethod | null;
	changed_because: string | null;
	compared: { method: string; answer: string | null; probability: number | null }[];
	uses: RecordUse[];
	artifact_id: number | null;
}

export interface LaterEvidence {
	group: EvidenceGroup;
	question_key: string | null;
	verdict: 'right' | 'wrong' | null;
	value: string | null;
	writer: string;
	source: string;
	at: string;
	detail: unknown;
}

export interface NotOffered {
	item: string;
	question_key: string;
	by: string;
	score: number | null;
}

export interface RecordDetail extends RecordLine {
	point: string;
	label: string;
	served_model: string | null;
	thresholds: unknown;
	/** Empty when `text_held` is set, and the questions then have only their type. */
	facts: Record<string, unknown>;
	questions: Record<string, Question>;
	text_held?: TextHeld | null;
	answers: Record<string, unknown> | null;
	composed: unknown;
	/** Null when the decision was recorded before mike noted this, as is `cut`. */
	missing: string[] | null;
	cut: string[] | null;
	sources: {
		kind: string;
		id: string;
		revision: string | null;
		happened_at: string | null;
		available_at: string | null;
	}[];
	not_offered: NotOffered[];
	items: RecordItem[];
	later: LaterEvidence[];
	links: {
		message_uuid: string | null;
		commit_sha: string | null;
		fleet_run_id: number | null;
		seat: string | null;
	};
	reviews: Review[];
}

export interface RetiredPoint {
	name: string;
	first_asked_at: string | null;
	last_asked_at: string | null;
	records: number;
	labelled: number;
	question_sets: string[];
	use: string;
}

/** One side of a comparison. A lost outcome is `assigned` and not `measured`, which is not a no. */
export interface HeldSide {
	assigned?: number;
	measured?: number;
	sessions?: number;
	yes?: number;
	/** Weighted by the chance of the draw, so not `yes` out of `measured`. */
	rate?: number | null;
}

export type HeldFinding =
	'too_few_sessions' | 'no_difference_shown' | 'more_when_sent' | 'less_when_sent';

/** What sessions did after a held lesson was sent by the draw, beside those it was kept from. */
export interface HeldComparison {
	scope?: string;
	measure?: string;
	meaning?: string;
	sent?: HeldSide;
	kept_back?: HeldSide;
	difference?: number | null;
	low?: number | null;
	high?: number | null;
	uneven_loss?: boolean;
	finding?: HeldFinding;
}

const ROOT = '/api/decisions';

export function modeSettingKey(point: string): string {
	return `decisions.${point}.mode`;
}

export function offReason(layer: DecisionLayer): string {
	return (layer.reason ?? 'off').replace(/^off:\s*/, '');
}

/** The API names this point as one mike no longer asks. */
export class RetiredPointError extends ApiError {}

/**
 * No answer from mike itself: the request failed, or a server in front of it answered in its place. mike
 * may have done what was asked all the same, so a change says that it may not have been saved.
 */
export class NoAnswerError extends ApiError {
	constructor(method: string, path: string, status = 0) {
		super(
			method === 'GET'
				? 'mike does not answer.'
				: 'mike did not answer, so this may not have been saved.',
			status,
			path
		);
	}
}

async function send<T>(method: string, path: string, body?: unknown): Promise<T> {
	let res: Response;
	const request: RequestInit = {
		method,
		headers: {
			accept: 'application/json',
			...(body === undefined ? {} : { 'content-type': 'application/json' })
		},
		...(body === undefined ? {} : { body: JSON.stringify(body) })
	};
	try {
		res = await fetch(path, request);
	} catch {
		throw new NoAnswerError(method, path);
	}
	if (res.ok) return (await res.json()) as T;
	let message = '';
	let retired = false;
	try {
		const answer = (await res.json()) as { error?: string; retired?: boolean };
		if (typeof answer.error === 'string' && answer.error.length > 0) message = answer.error;
		retired = answer.retired === true;
	} catch {
		// A body that is not JSON carries no sentence of mike's.
	}
	// mike gives a reason with every refusal. A server error without one comes from the proxy in front of it.
	if (message === '' && res.status >= 500) throw new NoAnswerError(method, path, res.status);
	if (message === '') message = `${method} ${path} failed: ${res.status} ${res.statusText}`;
	throw retired
		? new RetiredPointError(message, res.status, path)
		: new ApiError(message, res.status, path);
}

function read<T>(path: string): Promise<T> {
	return cachedGet(path, () => send<T>('GET', path));
}

const pointPath = (point: string) => `${ROOT}/points/${encodeURIComponent(point)}`;

export function getDecisionPoints(days: WindowDays): Promise<PointsReport> {
	return read(`${ROOT}/points?days=${days}`);
}

export function getDecisionPoint(point: string, days: WindowDays): Promise<PointDetail> {
	return read(`${pointPath(point)}?days=${days}`);
}

export interface RecordsQuery {
	days: WindowDays;
	show: RecordShow;
	/** Only decisions older than this one. */
	before?: number;
	limit?: number;
}

export function getDecisionRecords(point: string, query: RecordsQuery): Promise<RecordPage> {
	const params = new URLSearchParams({ days: String(query.days), show: query.show });
	if (query.before !== undefined) params.set('before', String(query.before));
	if (query.limit !== undefined) params.set('limit', String(query.limit));
	return read(`${pointPath(point)}/records?${params}`);
}

export function getDecisionRecord(id: number): Promise<RecordDetail> {
	return read(`${ROOT}/records/${id}`);
}

/** Days the comparison of held lessons covers. Draws are rare, so it does not follow the window. */
export const HELD_DAYS = 90;

/** Null from a mike that does not compare them. */
export async function getHeldComparisons(): Promise<HeldComparison[] | null> {
	const figures = await read<{
		receipts?: { held_lessons_compared?: { comparisons?: HeldComparison[] } };
	}>(`/api/supplied-items/figures?days=${HELD_DAYS}`);
	return figures.receipts?.held_lessons_compared?.comparisons ?? null;
}

export function getRetiredPoints(): Promise<{ points: RetiredPoint[] }> {
	return read(`${ROOT}/retired`);
}

export function getDecisionsCalibration(): Promise<DecisionsCalibration> {
	return read(`${ROOT}/calibration`);
}

/** What was read before is out of date after a change, also when its answer got lost on the way. */
async function changing<T>(run: () => Promise<T>): Promise<T> {
	try {
		return await run();
	} finally {
		await invalidateApiCache(ROOT);
	}
}

export async function reviewDecision(id: number, body: ReviewBody): Promise<Review[]> {
	return changing(async () => {
		const path = `${ROOT}/records/${id}/review`;
		return (await send<{ reviews: Review[] }>('POST', path, body)).reviews;
	});
}

export async function removeDecisionReview(id: number, questionKey: string): Promise<Review[]> {
	const params = new URLSearchParams({ question_key: questionKey });
	return changing(async () => {
		const path = `${ROOT}/records/${id}/review?${params}`;
		return (await send<{ reviews: Review[] }>('DELETE', path)).reviews;
	});
}

/**
 * Takes a chosen model out of use, so that mike goes back to its usual answer. Lessons keep models of
 * their own, behind a route of their own.
 */
export async function takeBackModel(
	point: string,
	model: SelectedModel,
	reason: string
): Promise<void> {
	const [path, body] =
		model.kind === 'lessons'
			? [`/api/lessons/selection/${model.model}/take-back`, { why: reason }]
			: [
					`${ROOT}/fitted/in-force`,
					{ point, variant: model.variant, axis: model.axis, artifact_id: null, reason }
				];
	await changing(() => send('POST', path, body));
}

export function decisionsExportHref(days: WindowDays, point?: string): `/api/${string}` {
	const only = point === undefined ? '' : `&point=${encodeURIComponent(point)}`;
	return `/api/decisions/export?days=${days}${only}`;
}
