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
	it('leaves built-in tools alone', () => {
		expect(toolDisplayName('Bash')).toBe('Bash');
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
