import type {
	ActivationCause,
	AnswerMethod,
	DecisionMode,
	EvidenceGroup,
	FitPhase,
	LoadStatus,
	PointState,
	Question,
	ReviewCause,
	TextHeld
} from '$lib/api/decisions';
import { capital, formatProbability } from './format';

export const STATES: readonly { value: PointState; word: string; empty: string }[] = [
	{ value: 'learned', word: 'Learned', empty: 'No learned points yet' },
	{ value: 'rule', word: 'Rule', empty: 'No point is settled by a rule' },
	{ value: 'unresolved', word: 'Unresolved', empty: 'No unresolved points' },
	{ value: 'inactive', word: 'Inactive', empty: 'No inactive points' }
];

export function stateWord(state: PointState): string {
	return STATES.find((s) => s.value === state)?.word ?? state;
}

export const MODES: readonly { value: DecisionMode; label: string }[] = [
	{ value: 'on', label: 'On' },
	{ value: 'shadow', label: 'Record only' },
	{ value: 'off', label: 'Off' }
];

export function modeWord(mode: string): string {
	return MODES.find((m) => m.value === mode)?.label ?? mode;
}

const OUTCOMES: Record<string, string> = {
	timeout: 'Timed out',
	http_error: 'Model server error',
	transport_error: 'Could not reach the model',
	schema_error: 'Unreadable answer',
	refused_admission: 'Not sent, model busy',
	refused_ceiling: 'Not sent, model busy',
	refused_rate: 'Not sent, model busy',
	refused_spend: 'Not sent, limit reached',
	refused_session_cap: 'Not sent, limit reached',
	no_key: 'Not sent, key missing',
	breaker_open: 'Not sent, model down',
	cancelled: 'Cancelled'
};

/** What happened to a call that brought no answer. */
export function outcomeWords(outcome: string): string {
	return OUTCOMES[outcome] ?? outcome;
}

const APPLIED: Record<string, string> = {
	sent: 'Sent',
	held: 'Held back',
	woken: 'Woken',
	warned: 'Warned',
	passed: 'Let pass',
	chosen: 'Chosen',
	skipped: 'Skipped',
	suggested: 'Suggested',
	ordered: 'Reordered',
	labelled: 'Labelled',
	pushed_back: 'Sent back',
	let_through: 'Let through',
	none: 'Nothing'
};

/** What mike did with an answer. */
export function appliedWords(applied: string | null): string {
	if (applied === null || applied === '') return 'Nothing';
	return APPLIED[applied] ?? applied;
}

/** What a consumer did with an answer: an action the page has no words for is written as sent, without its underscores. */
export function actionWords(action: string): string {
	const plain = action.replaceAll('_', ' ');
	return APPLIED[action] ?? capital(plain);
}

const WRITERS: Record<string, string> = {
	operator: 'you',
	git: 'git',
	session: 'session',
	code: 'rule',
	claude: 'Claude',
	jev: 'Jev',
	our_model: "mike's own model",
	unknown: 'writer not known'
};

export function writerWord(writer: string): string {
	return WRITERS[writer] ?? writer;
}

const METHODS: Record<AnswerMethod, string> = {
	local_model: "mike's model",
	learned: 'learned model',
	rule: 'rule in code',
	outside_model: 'outside model'
};

export function methodWord(method: string): string {
	return METHODS[method as AnswerMethod] ?? method;
}

/** One line of evidence. Right and wrong are said of proof, for and against of a clue, same and different of a reviewer. */
export function evidenceWords(
	evidence: { group: EvidenceGroup; verdict: 'right' | 'wrong'; writer: string } | null
): string {
	if (evidence === null) return '';
	const good = evidence.verdict === 'right';
	const writer = writerWord(evidence.writer);
	if (evidence.group === 'proven') return `${good ? 'proven right' : 'proven wrong'}, ${writer}`;
	if (evidence.group === 'partial') return `${good ? 'for' : 'against'}, ${writer}`;
	if (evidence.group === 'agreement') return `${good ? 'same' : 'different'}, ${writer}`;
	return 'writer not known';
}

export const CAUSES: readonly { value: ReviewCause; label: string }[] = [
	{ value: 'wrong_subject', label: 'Wrong subject' },
	{ value: 'missing_candidate', label: 'Missing candidate' },
	{ value: 'missing_evidence', label: 'Missing evidence' },
	{ value: 'stale_state', label: 'Stale facts' },
	{ value: 'truncation', label: 'Text cut off' },
	{ value: 'wording', label: 'Wording of the question' },
	{ value: 'invalid_options', label: 'Wrong options' },
	{ value: 'model_error', label: 'Model error' },
	{ value: 'threshold', label: 'Threshold' },
	{ value: 'composition', label: 'Answers combined wrongly' },
	{ value: 'late_delivery', label: 'Arrived too late' },
	{ value: 'consumer_ignored_result', label: 'Result ignored' },
	{ value: 'incorrect_label', label: 'Wrong label' },
	{ value: 'unknown', label: 'Unknown' }
];

export function causeWord(cause: string): string {
	return CAUSES.find((c) => c.value === cause)?.label ?? cause;
}

const ACTIVATION_CAUSES: Record<ActivationCause, string> = {
	better: 'Did better on newer cases',
	faster: 'Same answers, faster',
	worse_in_use: 'Did worse in use',
	unreadable: 'Could not be read',
	evidence_withdrawn: 'Its evidence was withdrawn',
	by_hand: 'By hand'
};

export function activationCause(cause: string): string {
	return ACTIVATION_CAUSES[cause as ActivationCause] ?? cause;
}

const ROLES: Record<string, string> = {
	fit: 'training and testing',
	test_only: 'only for testing',
	review: 'kept, not used'
};

/** What mike does with the evidence of a source. */
export function roleWord(role: string): string {
	return ROLES[role] ?? role;
}

const PHASES: Record<FitPhase, string> = {
	train: 'To train',
	calibration: 'To calibrate',
	test: 'To test'
};

export function phaseWord(phase: string): string {
	return PHASES[phase as FitPhase] ?? phase;
}

const PROOFS: Record<string, string> = {
	proven: 'Proven',
	no_cut: 'No limit could be chosen',
	too_few_applied_families: 'Too few sessions where a lesson applied',
	too_few_drawn_families: 'Too few sessions that got a lesson by the draw',
	loses_too_much: 'It would hold back too many lessons that apply',
	loses_used_lessons: 'It would hold back lessons that sessions used',
	spares_too_little: 'It would hold back too few lessons that do not apply',
	no_better_than_today: 'No better than what mike sends today'
};

/** What the test of a model for lessons found. */
export function proofWords(proof: string): string {
	return PROOFS[proof] ?? proof;
}

const HELD_FINDINGS: Record<string, string> = {
	no_difference_shown: 'No difference shown',
	more_when_sent: 'More often when sent',
	less_when_sent: 'Less often when sent'
};

export function heldFindingWords(finding: string): string {
	return HELD_FINDINGS[finding] ?? finding;
}

const LOADS: Record<LoadStatus, string> = {
	loaded: 'Loaded',
	corrupt: 'Could not read the model',
	too_new: 'Needs a newer mike',
	stopped: 'Not in use'
};

/** What a machine did with a learned model. */
export function loadWord(status: string): string {
	return LOADS[status as LoadStatus] ?? status;
}

const TYPES: Record<Question['type'], string> = {
	noul: 'yes or no',
	choice: 'one of several',
	score: 'a number'
};

export function questionType(type: string): string {
	return TYPES[type as Question['type']] ?? type;
}

/** The question something is about. A source can hold for all of a point's questions. */
export function axisWord(axis: string): string {
	return axis === '*' ? 'every question' : axis;
}

/** An answer as the reader says it: the two answers of a yes-or-no question are stored as true and false. */
export function answerWord(answer: string): string {
	if (answer === 'true') return 'yes';
	return answer === 'false' ? 'no' : answer;
}

/** "m3, 35%" */
export function answerWithChance(answer: string, probability: number | null | undefined): string {
	const word = answerWord(answer);
	return probability === null || probability === undefined
		? word
		: `${word}, ${formatProbability(probability)}`;
}

/** "1 point", "3 points" */
export function counted(n: number, one: string, many = `${one}s`): string {
	return `${n.toLocaleString('en-GB')} ${n === 1 ? one : many}`;
}

const HELD: Record<TextHeld, { decision: string; version: string }> = {
	withdrawn: {
		decision: 'its session or turn is left out of what mike learns from, or is gone',
		version:
			'the session or turn it was taken from is left out of what mike learns from, or is gone'
	},
	left_out: {
		decision:
			'this decision holds words of a session or turn that is left out of what mike learns from',
		version:
			'the decision it was taken from holds words of a session or turn that is left out of what mike learns from'
	},
	sources_not_known: {
		decision: 'this older decision does not say whose words it holds',
		version: 'the decision it was taken from does not say whose words it holds'
	}
};

/** Why the question and the facts of a decision are missing on its page. */
export function heldDecision(held: TextHeld): string {
	return `The question and the facts are not shown: ${HELD[held]?.decision ?? 'mike holds the text back'}.`;
}

/** Why the text of a question's version is missing. It is copied from a stored decision. */
export function heldVersion(held: TextHeld): string {
	return `The text is not shown: ${HELD[held]?.version ?? 'mike holds it back'}.`;
}
