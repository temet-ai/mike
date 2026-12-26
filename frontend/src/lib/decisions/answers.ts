import type { Question, RecordDetail, RecordItem, RecordUse } from '$lib/api/decisions';
import { capital, formatInstant, hasTime, questionText, textOf } from './format';
import { answerWithChance, answerWord } from './words';

/** One line under a question: an answer that was on offer, with the chance the model gave it. */
export interface OptionRow {
	key: string;
	/** The option as shown: "yes" and "no" where they are stored as true and false. */
	name: string;
	/** What it means, with its times in local time. */
	text: string;
	chance: number | null;
	chosen: boolean;
}

function fieldOf(answer: unknown, key: string): unknown {
	return typeof answer === 'object' && answer !== null
		? (answer as Record<string, unknown>)[key]
		: undefined;
}

const numberOf = (value: unknown) => (typeof value === 'number' ? value : null);

function chanceOf(answer: unknown, option: string): number | null {
	return numberOf(fieldOf(fieldOf(answer, 'probabilities'), option));
}

/** Plain character order, `m1`, `m10`, `m2`: the order the model was sent them in. */
const inSentOrder = (keys: string[]) => keys.sort((a, b) => (a < b ? -1 : a > b ? 1 : 0));

/**
 * The answers on offer in the order the model was sent them, never by probability. Null for a
 * question of a shape this page does not know, which is then shown as stored.
 */
function weighed(answer: unknown, choice: unknown): Record<string, string> | null {
	const chances = fieldOf(answer, 'probabilities');
	const names =
		typeof chances === 'object' && chances !== null
			? Object.keys(chances)
			: typeof choice === 'string'
				? [choice]
				: [];
	return names.length === 0 ? null : Object.fromEntries(names.map((name) => [name, '']));
}

export function optionRows(question: Question, answer: unknown): OptionRow[] | null {
	const { type, criteria } = question;
	const choice = fieldOf(answer, 'choice');
	// Without the text of the question, the answer still names the options it weighed.
	const offered = type === 'choice' ? (criteria ?? weighed(answer, choice)) : null;
	if (type === 'choice' && offered !== null) {
		return inSentOrder(Object.keys(offered)).map((key) => ({
			key,
			name: key,
			text: questionText(offered[key]),
			chance: chanceOf(answer, key),
			chosen: key === choice
		}));
	}
	if (type === 'noul') {
		const yes = numberOf(fieldOf(answer, 'noul'));
		const no = yes === null ? null : 1 - yes;
		return [
			{
				key: 'true',
				name: 'yes',
				text: questionText(criteria?.true),
				chance: yes,
				chosen: yes !== null && yes >= 0.5
			},
			{
				key: 'false',
				name: 'no',
				text: questionText(criteria?.false),
				chance: no,
				chosen: yes !== null && yes < 0.5
			}
		];
	}
	if (type === 'score') {
		const score = numberOf(fieldOf(answer, 'score'));
		const steps = Array.isArray(criteria)
			? criteria.map((text, step): [string, unknown] => [String(step), text])
			: Object.entries(weighed(answer, score === null ? null : String(Math.round(score))) ?? {});
		if (steps.length === 0) return null;
		return steps.map(([step, text]) => ({
			key: step,
			name: step,
			text: questionText(text),
			chance: chanceOf(answer, step),
			chosen: score !== null && String(Math.round(score)) === step
		}));
	}
	return null;
}

/** Whether a question or its answers hold times, which are shown in another zone than the model read them in. */
export function hasTimes(question: Question): boolean {
	return hasTime(textOf([question.instructions, ...Object.values(question.criteria ?? {})]));
}

/** The names of questions, without those that hold the id of one case and so say nothing of the version. */
export const lastingNames = (keys: readonly string[]) => keys.filter((key) => idOf(key) === null);

/** Questions that say the same, with that text once. */
export interface QuestionGroup {
	question: Question;
	keys: string[];
}

/** Stands in a shared text for the part of it that changes from question to question. */
const CHANGES = '<id>';

/** The end of a key that names one thing of many: the 7 of "lesson_7". */
function idOf(key: string): string | null {
	return /_([A-Za-z]*\d[A-Za-z0-9]*)$/.exec(key)?.[1] ?? null;
}

/**
 * The questions with each distinct text once. Questions that differ only in the id their key ends with
 * share one text, in which `<id>` stands for it. The order is the one sent.
 */
export function questionGroups(questions: Record<string, Question>): QuestionGroup[] {
	const groups = new Map<string, QuestionGroup>();
	for (const [key, question] of Object.entries(questions)) {
		const id = idOf(key);
		const own = JSON.stringify(question);
		const shared =
			id === null
				? own
				: own.replace(new RegExp(`(?<![A-Za-z0-9])${id}(?![A-Za-z0-9])`, 'g'), CHANGES);
		const group = groups.get(shared);
		if (group === undefined) groups.set(shared, { question, keys: [key] });
		else {
			group.question = JSON.parse(shared) as Question;
			group.keys.push(key);
		}
	}
	return [...groups.values()];
}

/** One question of several: what the model answered, and the chances of the other answers. */
export interface ModelAnswer {
	/** Null when no answer came back. */
	word: string | null;
	chance: number | null;
	others: { name: string; chance: number }[];
}

export function modelAnswer(
	question: Question | undefined,
	answer: unknown,
	item: RecordItem | undefined
): ModelAnswer {
	const rows = question === undefined ? null : optionRows(question, answer);
	const chosen = rows?.find((row) => row.chosen);
	const score = question?.type === 'score' ? numberOf(fieldOf(answer, 'score')) : null;
	const stored = item?.model_answer ?? null;
	const told =
		stored !== null
			? answerWord(stored)
			: rows === null && answer !== null && answer !== undefined
				? textOf(answer)
				: null;
	return {
		word: score !== null ? String(score) : (chosen?.name ?? told),
		chance: chosen?.chance ?? item?.probability ?? null,
		others: (rows ?? []).flatMap(({ name, chance, chosen: is }) =>
			is || chance === null ? [] : [{ name, chance }]
		)
	};
}

/** What became of an answer on its way to where it was used. */
export function receiptWords(use: RecordUse): string {
	if (use.status === 'delivered')
		return `Arrived${use.destination ? ` at ${use.destination}` : ''}${use.delivered_at ? `, ${formatInstant(use.delivered_at)}` : ''}`;
	if (use.status === 'not_delivered')
		return `Did not arrive${use.failure ? `: ${use.failure}` : ''}`;
	return use.status === 'no_action' ? 'mike left things as they were' : 'Not confirmed yet';
}

/** Why mike used something else than the model answered. Empty when it did not. */
export function changeWords(item: RecordItem): string {
	if (!wasOverridden(item)) return '';
	return item.changed_because ? capital(item.changed_because) : 'The reason was not recorded.';
}

/** The answers a review may name. The server refuses any other. */
export function reviewOptions(question: Question): { value: string; label: string }[] {
	if (question.type === 'noul')
		return [
			{ value: 'true', label: 'Yes' },
			{ value: 'false', label: 'No' }
		];
	if (question.type === 'score')
		return (question.criteria ?? []).map((text, step) => ({
			value: String(step),
			label: `${step}: ${questionText(text)}`
		}));
	return inSentOrder(Object.keys(question.criteria ?? {})).map((key) => ({
		value: key,
		label: `${key}: ${questionText(question.criteria[key])}`
	}));
}

/** What the model answered, in the few words of a table cell or a band. Null when it gave no answer. */
export function answerSummary(
	record: Pick<RecordDetail, 'answer' | 'probability' | 'question_count'>
): string | null {
	if (record.question_count > 1) return `${record.question_count} questions`;
	return record.answer === null || record.answer === undefined
		? null
		: answerWithChance(record.answer, record.probability);
}

/** Whether what mike used is something other than what the model answered. */
export function wasOverridden(item: RecordItem): boolean {
	return item.used !== null && item.used !== undefined && item.used !== item.model_answer;
}

/** Yes once a receipt shows it arrived, no once one shows it did not, null without a receipt. */
export function tookEffect(items: readonly RecordItem[] | undefined): boolean | null {
	const uses = (items ?? []).flatMap((item) => item.uses ?? []);
	if (uses.some((use) => use.status === 'not_delivered')) return false;
	return uses.some((use) => use.status === 'delivered') ? true : null;
}
