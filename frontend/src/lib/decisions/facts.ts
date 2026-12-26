import { parseIso } from '$lib/time';

export interface Fact {
	key: string;
	value: string;
}

/** One message, lesson or other thing among the facts, laid out for reading. */
export interface FactBlock {
	/** Its id, or the key it stands under. */
	name: string | null;
	/** Points in time, as sent. */
	times: Fact[];
	/** Values of a few words. */
	notes: Fact[];
	/** Texts, with their line breaks. */
	texts: Fact[];
	/** Values with parts of their own, which are shown as stored. */
	rest: { key: string; value: unknown }[];
}

type Fields = Record<string, unknown>;

const isFields = (value: unknown): value is Fields =>
	typeof value === 'object' && value !== null && !Array.isArray(value);

const NAMES = ['id', 'name', 'key'];
const BODIES = ['text', 'body', 'message'];
const SHORT = 60;
const INSTANT = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/;

/** Whether a text is what the block itself says, so that its key adds nothing. */
export function isBody(key: string): boolean {
	return BODIES.includes(key);
}

function blockOf(fields: Fields, under: string | null): FactBlock {
	const named = under === null ? NAMES.find((key) => typeof fields[key] === 'string') : undefined;
	const block: FactBlock = {
		name: named === undefined ? under : String(fields[named]),
		times: [],
		notes: [],
		texts: [],
		rest: []
	};
	for (const [key, value] of Object.entries(fields)) {
		if (key === named) continue;
		if (typeof value === 'object' && value !== null) block.rest.push({ key, value });
		else if (typeof value !== 'string') block.notes.push({ key, value: String(value) });
		else if (INSTANT.test(value) && parseIso(value) !== null) block.times.push({ key, value });
		else if (value.length <= SHORT && !value.includes('\n')) block.notes.push({ key, value });
		else block.texts.push({ key, value });
	}
	// The one thing a message says is its text, however short.
	const said = block.notes.findIndex(({ key }) => BODIES.includes(key));
	if (block.texts.length === 0 && said !== -1) block.texts = block.notes.splice(said, 1);
	return block;
}

/** A list of short texts, such as names. Null for a value that is none. */
export function wordList(value: unknown): string[] | null {
	const isWord = (one: unknown) =>
		typeof one === 'string' && one.trim() !== '' && one.length <= SHORT && !one.includes('\n');
	return Array.isArray(value) && value.length > 0 && value.every(isWord) ? value : null;
}

/** A list of things, a map of them or a map of texts as blocks. Null for a value that is none of these. */
export function factBlocks(value: unknown): FactBlock[] | null {
	if (Array.isArray(value))
		return value.length > 0 && value.every(isFields)
			? value.map((fields) => blockOf(fields, null))
			: null;
	if (!isFields(value)) return null;
	const entries = Object.entries(value);
	if (entries.length === 0) return null;
	if (entries.every(([, fields]) => isFields(fields)))
		return entries.map(([key, fields]) => blockOf(fields as Fields, key));
	if (entries.every(([, text]) => typeof text === 'string'))
		return entries.map(([key, text]) => blockOf({ text }, key));
	return [blockOf(value, null)];
}
