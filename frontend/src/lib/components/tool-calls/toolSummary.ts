import { cdSplit } from './cdSplit';
import { isRecord, parseMcpName, strField } from './toolRegistry';

/** The fields a tool call needs to be summarised, shared by the /tools feed and the session's tool uses. */
export interface SummarisableCall {
	tool_name: string;
	input?: unknown;
	file_path?: string | null;
}

/** MCP tools read "server · method" in plain words; every other tool keeps its name. */
export function toolDisplayName(name: string): string {
	const mcp = parseMcpName(name);
	if (!mcp) return name;
	// A plugin's server is `plugin_<plugin>_<server>`: the plugin reads as the name.
	const plugin = /^plugin_(.+)_([^_]+)$/.exec(mcp.server);
	const server = (plugin ? plugin[1]! : mcp.server.replace(/^plugin_/, '')).replace(/_/g, ' ');
	const method = mcp.method.replace(/_/g, ' ');
	// `ask-kit` + `ask` repeats itself; the call's own text follows instead.
	if (plugin && plugin[2] === mcp.method) return server;
	// `repl` + `repl` names one thing once.
	if (server === method) return server;
	return `${server} · ${method}`;
}

const SUMMARY_FIELDS = [
	'file_path',
	'title',
	'summary',
	'description',
	'skill',
	'command',
	'pattern',
	'url',
	'query',
	'question',
	'path',
	'prompt',
	'message',
	'tldr',
	'code',
	'slug'
] as const;

export interface ToolSummary {
	/** A leading folder or recipient, set apart from the text by a chevron. */
	lead: string | null;
	text: string;
	/** The whole command or message, for the hover. */
	full: string;
}

/** A one-line summary reads as plain text: markdown code ticks are dropped, the hover keeps the original. */
function plain(text: string): string {
	return text.replace(/`/g, '');
}

function firstLine(v: string): string | null {
	const line = v.split('\n').find((l) => l.trim().length > 0);
	return line ? plain(line.trim()) : null;
}

/** Statements that only set the scene for the command: environment, sourcing, changing folder. */
const PREAMBLE =
	/^(?:export\s|[A-Za-z_]\w*=(?:"[^"]*"|'[^']*'|\$\([\s\S]*\)|\S*)$|set\s+[-+][a-z]|\.\s+\S|source\s+\S|cd\s+\S)/;

/**
 * Where the first statement that is not a preamble begins. Statements end at a newline, `;` or
 * `&&` outside quotes and `$( )`, so a multi-line `export X="$(…)"` counts as one.
 */
function afterPreamble(script: string): string {
	let quote: string | null = null;
	let depth = 0;
	let start = 0;
	let i = 0;
	const n = script.length;
	const skipIfPreamble = (end: number, next: number): boolean => {
		const stmt = script.slice(start, end).trim();
		if (stmt === '') {
			start = next;
			return true;
		}
		if (!PREAMBLE.test(stmt)) return false;
		start = next;
		return true;
	};
	while (i < n) {
		const c = script[i]!;
		if (quote) {
			if (c === '\\' && quote === '"') i++;
			else if (c === quote) quote = null;
		} else if (c === '"' || c === "'") quote = c;
		else if (c === '$' && script[i + 1] === '(') {
			depth++;
			i++;
		} else if (c === ')' && depth > 0) depth--;
		else if (depth === 0 && (c === '\n' || c === ';' || (c === '&' && script[i + 1] === '&'))) {
			const width = c === '&' ? 2 : 1;
			if (!skipIfPreamble(i, i + width)) return script.slice(start);
			i += width - 1;
		}
		i++;
	}
	const last = script.slice(start);
	return PREAMBLE.test(last.trim()) ? script : last;
}

/**
 * A shell command as one line: `folder › the command that runs`, with the whole command for the
 * hover. Leading `export`, `set -a`, `source` and `cd` statements are skipped.
 */
export function summariseCommand(command: string, description?: string | null): ToolSummary | null {
	const split = cdSplit(command.trim());
	const body = split?.rest ?? command;
	const text =
		(description && firstLine(description)) ?? firstLine(afterPreamble(body)) ?? firstLine(body);
	return text ? { lead: split?.folder ?? null, text, full: command } : null;
}

/** AskUserQuestion carries its questions in a list; the row reads the question text. */
function askedQuestions(input: unknown): string[] {
	if (!isRecord(input) || !Array.isArray(input.questions)) return [];
	return input.questions
		.map((q) => (isRecord(q) && typeof q.question === 'string' ? q.question.trim() : ''))
		.filter((q) => q.length > 0);
}

/** What the call did, in words: a Bash call reads `folder › description`, a message its first line. */
export function summariseToolCall(row: SummarisableCall): ToolSummary | null {
	if (row.file_path) return { lead: null, text: row.file_path, full: row.file_path };
	if (row.tool_name === 'Bash') {
		const command = strField(row.input, 'command');
		if (command) {
			const summary = summariseCommand(command, strField(row.input, 'description'));
			if (summary) return summary;
		}
	}
	if (row.tool_name === 'AskUserQuestion') {
		const questions = askedQuestions(row.input);
		const first = questions[0] ? firstLine(questions[0]) : null;
		if (first) return { lead: null, text: first, full: questions.join('\n') };
	}
	if (row.tool_name === 'SendMessage') {
		const message = strField(row.input, 'message');
		const summary = strField(row.input, 'summary');
		const line = (summary && firstLine(summary)) ?? (message ? firstLine(message) : null);
		if (line) {
			return { lead: strField(row.input, 'to'), text: line, full: message ?? line };
		}
	}
	if (row.tool_name === 'TaskStop') {
		const id = strField(row.input, 'task_id') ?? strField(row.input, 'shell_id');
		if (id) return { lead: null, text: `task ${id.slice(0, 8)}`, full: id };
	}
	for (const field of SUMMARY_FIELDS) {
		const v = strField(row.input, field);
		if (v === null) continue;
		const line = firstLine(v);
		if (line) return { lead: null, text: line, full: v };
	}
	if (isRecord(row.input) && Object.keys(row.input).length > 0) {
		const json = JSON.stringify(row.input);
		return { lead: null, text: plain(json), full: json };
	}
	return null;
}
