import { describe, expect, it } from 'vitest';
import { summariseCommand, summariseToolCall, toolDisplayName } from './toolSummary';

describe('toolDisplayName', () => {
	it('reads an MCP server and method in words', () => {
		expect(toolDisplayName('mcp__tether__roster')).toBe('tether · roster');
		expect(toolDisplayName('mcp__mike__get_session_overview')).toBe('mike · get session overview');
	});
	it('names a plugin once when its server repeats the method', () => {
		expect(toolDisplayName('mcp__plugin_ask-kit_ask__ask')).toBe('ask-kit');
	});
	it('names a tool once when server and method match', () => {
		expect(toolDisplayName('mcp__repl__repl')).toBe('repl');
	});
	it('leaves built-in tools alone', () => {
		expect(toolDisplayName('Bash')).toBe('Bash');
	});
});

describe('summariseCommand preambles', () => {
	it('shows the command that runs, not the environment set-up before it', () => {
		const cmd =
			'cd /x/mike && export MIKE_TEST_ADMIN_URL="$(grep -m1 foo\n  bar)"\nscripts/cx nextest run -p mike';
		const s = summariseCommand(cmd);
		expect(s?.lead).toBe('mike');
		expect(s?.text).toBe('scripts/cx nextest run -p mike');
		expect(s?.full).toBe(cmd);
	});
	it('skips set -a, source and ; separated statements', () => {
		expect(summariseCommand('set -a; . .env; set +a; make test')?.text).toBe('make test');
	});
	it('skips a bare variable assignment', () => {
		expect(
			summariseCommand('F=$(git diff --name-only | tr "\\n" " "); (timeout 5 eslint $F)')?.text
		).toBe('(timeout 5 eslint $F)');
	});
	it('reads past quotes nested inside $( ) in an export', () => {
		const cmd = `export MIKE_TEST_ADMIN_URL="$(grep -m1 -E '^(export )?MIKE_TEST_ADMIN_URL=' /x/.env | sed -E 's/^(export )?MIKE_TEST_ADMIN_URL=//; s/^"//; s/"$//')"; scripts/cx nextest run --profile ci -p mike --test e2e`;
		expect(summariseCommand(cmd)?.text).toBe(
			'scripts/cx nextest run --profile ci -p mike --test e2e'
		);
	});
	it('keeps a command with only preambles', () => {
		expect(summariseCommand('export A=1')?.text).toBe('export A=1');
	});
});

describe('summariseToolCall', () => {
	it('summarises an ask by its question, not its `about`', () => {
		const s = summariseToolCall({
			tool_name: 'mcp__plugin_ask-kit_ask__ask',
			input: { about: 'code', question: 'Where is the gap formatted?\nMore.' }
		});
		expect(s?.text).toBe('Where is the gap formatted?');
		expect(s?.full).toBe('Where is the gap formatted?\nMore.');
	});
	it('summarises AskUserQuestion by the question text', () => {
		const s = summariseToolCall({
			tool_name: 'AskUserQuestion',
			input: { questions: [{ question: 'Ship it?', header: 'Ship', options: [] }] }
		});
		expect(s?.text).toBe('Ship it?');
	});
	it('splits a leading cd off a Bash command and prefers its description', () => {
		const s = summariseToolCall({
			tool_name: 'Bash',
			input: { command: 'cd /a/frontend && npm test', description: 'Run the tests' }
		});
		expect(s).toEqual({
			lead: 'frontend',
			text: 'Run the tests',
			full: 'cd /a/frontend && npm test'
		});
	});
	it('has nothing to say for a call without input', () => {
		expect(summariseToolCall({ tool_name: 'mcp__tether__roster', input: {} })).toBeNull();
	});
	it('drops code ticks from the one-line text and keeps them in the hover', () => {
		const q = 'Where is the `about` parameter of the `ask` tool?';
		expect(
			summariseToolCall({ tool_name: 'mcp__plugin_ask-kit_ask__ask', input: { question: q } })
		).toEqual({
			lead: null,
			text: 'Where is the about parameter of the ask tool?',
			full: q
		});
	});
	it('reads a long shell command as its first line after the folder', () => {
		const command = 'cd /a/frontend && python3 - <<EOF\nprint(1)\nEOF';
		expect(summariseCommand(command)).toEqual({
			lead: 'frontend',
			text: 'python3 - <<EOF',
			full: command
		});
	});
});
