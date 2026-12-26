import { describe, expect, it } from 'vitest';
import type { Question } from '$lib/api/decisions';
import {
	answerSummary,
	hasTimes,
	lastingNames,
	modelAnswer,
	optionRows,
	questionGroups,
	reviewOptions,
	tookEffect,
	wasOverridden
} from './answers';
import { recordFixture, severalQuestionsFixture, unansweredFixture } from './__fixtures__/records';
import { formatInstant } from './format';
import { answerWithChance, appliedWords, evidenceWords, outcomeWords } from './words';

const record = recordFixture();
const parent = record.questions.parent as Question;
const several = severalQuestionsFixture();

describe('times in the answers on offer', () => {
	it('are local in what is read, and stay in the value that is stored', () => {
		const at = '2026-12-26T18:58:40.246601+00:00';
		const timed: Question = {
			type: 'choice',
			instructions: 'Which one?',
			criteria: { [at]: `Queued at ${at}.` }
		};
		const text = `Queued at ${formatInstant(at)}.`;
		expect(optionRows(timed, null)?.map((row) => [row.key, row.text])).toEqual([[at, text]]);
		expect(reviewOptions(timed)).toEqual([{ value: at, label: `${at}: ${text}` }]);
		expect([timed, parent].map(hasTimes)).toEqual([true, false]);
	});
});

describe('names of questions', () => {
	it('leaves out those that hold the id of one case', () => {
		expect(lastingNames(['step_1336603', 'corrected', 'lesson_7a'])).toEqual(['corrected']);
	});
});

describe('optionRows', () => {
	it('names the options the model weighed when the text of the question is held back', () => {
		const rows = optionRows({ type: 'choice' } as Question, record.answers?.parent);
		const full = optionRows(parent, record.answers?.parent);
		expect(rows?.map((row) => [row.key, row.chance, row.chosen])).toEqual(
			full?.map((row) => [row.key, row.chance, row.chosen])
		);
		expect(rows?.every((row) => row.text === '')).toBe(true);
	});

	it('keeps the order the model was sent, which is by character and not by chance', () => {
		const rows = optionRows(parent, record.answers?.parent);
		expect(rows?.map((r) => [r.name, r.chance, r.chosen])).toEqual([
			['m1', 0.21, false],
			['m10', 0.13, false],
			['m2', 0.31, false],
			['m3', 0.35, true]
		]);
	});

	it('offers both answers of a yes-or-no question and one line per step for a number', () => {
		const rows = (key: string) =>
			optionRows(several.questions[key] as Question, several.answers?.[key]);
		expect(rows('corrected')).toMatchObject([
			{ name: 'yes', chance: 0.83, chosen: true },
			{ name: 'no', text: 'It does not.', chosen: false }
		]);
		const no = optionRows(several.questions.corrected as Question, { noul: 0.25 });
		expect(no?.map((r) => [r.name, r.chance, r.chosen])).toEqual([
			['yes', 0.25, false],
			['no', 0.75, true]
		]);
		expect(rows('done')?.map((r) => [r.name, r.chosen, r.chance])).toEqual([
			['0', false, null],
			['1', true, null],
			['2', false, null]
		]);
	});

	it('shows the options without chances when there is no answer', () => {
		const rows = optionRows(parent, unansweredFixture().answers);
		expect(rows).toHaveLength(4);
		expect(rows?.every((r) => r.chance === null && !r.chosen)).toBe(true);
	});

	it('gives up on a question of a shape it does not know', () => {
		expect(optionRows({ type: 'box' } as unknown as Question, null)).toBeNull();
	});
});

describe('questionGroups', () => {
	const about = (instructions: string, yes = 'It is.'): Question => ({
		type: 'noul',
		instructions,
		criteria: { true: yes, false: 'It is not.' }
	});

	it('says once what several questions ask of one thing each', () => {
		const groups = questionGroups({
			note_12: about('Is `notes.12` about the 2 pages of the task?'),
			note_7: about('Is `notes.7` about the 2 pages of the task?'),
			order_7: about('Does `notes.7` come first?')
		});
		expect(groups.map((g) => [g.keys, g.question.instructions])).toEqual([
			[['note_12', 'note_7'], 'Is `notes.<id>` about the 2 pages of the task?'],
			[['order_7'], 'Does `notes.7` come first?']
		]);
	});

	it('keeps questions apart that differ in more than the thing they are about', () => {
		const groups = questionGroups({
			note_2: about('Is `notes.2` about the 2 pages of the task?'),
			note_7: about('Is `notes.7` about the 2 pages of the task?'),
			note_8: about('Is `notes.8` about the 2 pages of the task?', 'It names one.')
		});
		expect(groups.map((g) => g.keys)).toEqual([['note_2'], ['note_7'], ['note_8']]);
		expect(questionGroups(several.questions)).toHaveLength(3);
	});
});

describe('modelAnswer', () => {
	const of = (key: string) =>
		modelAnswer(
			several.questions[key],
			several.answers?.[key],
			several.items.find((item) => item.question_key === key)
		);

	it('names what was chosen and gives the others their chance', () => {
		expect(of('reaction')).toEqual({
			word: 'corrected',
			chance: 0.996,
			others: [{ name: 'accepted', chance: 0.004 }]
		});
		expect(of('done')).toEqual({ word: '1.2', chance: 0.83, others: [] });
	});

	it('has nothing to say without an answer, and takes the stored one where there is no question', () => {
		expect(modelAnswer(parent, undefined, undefined).word).toBeNull();
		expect(modelAnswer(undefined, undefined, several.items[0]).word).toBe('yes');
	});
});

describe('reviewOptions', () => {
	it('sends the answers as the server stores them', () => {
		const values = (question: Question) => reviewOptions(question).map((o) => o.value);
		expect(values(several.questions.corrected as Question)).toEqual(['true', 'false']);
		expect(values(several.questions.done as Question)).toEqual(['0', '1', '2']);
		expect(values(parent)).toEqual(['m1', 'm10', 'm2', 'm3']);
	});
});

describe('words of a decision', () => {
	it('sums up what the model answered', () => {
		expect(answerSummary(record)).toBe('m3, 35%');
		expect(answerSummary(several)).toBe('3 questions');
		expect(answerSummary(unansweredFixture())).toBeNull();
		expect(answerWithChance('false', 0.88)).toBe('no, 88%');
	});

	it('says whether mike used something else and whether it arrived', () => {
		expect(record.items.map(wasOverridden)).toEqual([true]);
		expect(several.items.map(wasOverridden)).toEqual([false, true, false]);
		expect(tookEffect(record.items)).toBe(true);
		expect(tookEffect(several.items)).toBeNull();
		expect(tookEffect(undefined)).toBeNull();
	});

	it('keeps right and wrong for proof', () => {
		const words = (group: 'proven' | 'partial' | 'agreement', writer: string) =>
			evidenceWords({ group, verdict: 'wrong', writer });
		expect(words('proven', 'git')).toBe('proven wrong, git');
		expect(words('partial', 'session')).toBe('against, session');
		expect(words('agreement', 'claude')).toBe('different, Claude');
		expect(evidenceWords(null)).toBe('');
	});

	it('shows a word it does not know as sent', () => {
		expect([outcomeWords('timeout'), outcomeWords('brand_new')]).toEqual([
			'Timed out',
			'brand_new'
		]);
		expect([appliedWords(null), appliedWords('held'), appliedWords('spun')]).toEqual([
			'Nothing',
			'Held back',
			'spun'
		]);
	});
});
