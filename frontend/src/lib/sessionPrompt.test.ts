import { describe, it, expect } from 'vitest';
import { operatorPromptText, promptHeadline, withoutTaggedText } from './sessionPrompt';

describe('operatorPromptText', () => {
	it('unwraps the title-gen envelope to the operator prompt', () => {
		const raw =
			'<session>\nget from the triage map the next set of tasks to work on.\n</session>\n\n' +
			'Write the title in the predominant language of the session — a stray word or code ' +
			"token in another language doesn't change it.";
		expect(operatorPromptText(raw)).toBe(
			'get from the triage map the next set of tasks to work on.'
		);
	});

	it('keeps the whole inner prompt, however long or multi-line', () => {
		const inner = 'first line\n\nsecond line, with detail\n\nthird line';
		expect(operatorPromptText(`<session>\n${inner}\n</session>\n\nWrite the title.`)).toBe(inner);
	});

	it('unwraps at the envelope tag when the prompt itself quotes one', () => {
		const raw =
			'<session>\ncan you fix the session page that it shows the <session> in the line\n' +
			'</session>\n\nWrite the title in the language the user wrote in.';
		expect(operatorPromptText(raw)).toBe(
			'can you fix the session page that it shows the <session> in the line'
		);
	});

	it('leaves a genuine prompt that mentions a session tag mid-sentence alone', () => {
		const raw = 'the row shows a literal <session> tag — strip it';
		expect(operatorPromptText(raw)).toBe(raw);
	});

	it('leaves an ordinary prompt untouched', () => {
		const raw = 'Implement JWT-based auth middleware for the Express API.';
		expect(operatorPromptText(raw)).toBe(raw);
	});

	it('returns an empty string for a missing prompt', () => {
		expect(operatorPromptText(null)).toBe('');
		expect(operatorPromptText(undefined)).toBe('');
		expect(operatorPromptText('')).toBe('');
	});

	it('returns an empty string for an envelope with no operator text', () => {
		expect(operatorPromptText('<session>\n\n</session>\n\nWrite the title.')).toBe('');
	});
});

describe('operatorPromptText — relay envelopes', () => {
	it('unwraps a teammate-message envelope', () => {
		expect(
			operatorPromptText(
				'<teammate-message teammate_id="team-lead"> Build a project-scoped sessions page </teammate-message>'
			)
		).toBe('Build a project-scoped sessions page');
	});

	it('unwraps an agent-message envelope', () => {
		expect(
			operatorPromptText('<agent-message from="coordinator">Audit the retry path</agent-message>')
		).toBe('Audit the retry path');
	});

	it('unwraps a truncated envelope that never closed', () => {
		expect(operatorPromptText('<teammate-message teammate_id="x"> Read the design spec and')).toBe(
			'Read the design spec and'
		);
	});

	it('leaves a prompt that merely quotes the tag mid-sentence alone', () => {
		const raw = 'the row still shows <teammate-message> in the name, fix it';
		expect(operatorPromptText(raw)).toBe(raw);
	});

	it('still unwraps the title-gen envelope first', () => {
		expect(operatorPromptText('<session>fix the retry backoff</session>\nWrite the title...')).toBe(
			'fix the retry backoff'
		);
	});
});

describe('operatorPromptText — system-reminder wrappers', () => {
	it('uses the relayed message inside a reminder', () => {
		const raw =
			'<system-reminder id="f17c8e5e21bdff73">\nAnother Claude session sent a message while you were working:\n<cross-session-message from="x" from-name="y">\nA correction to your brief.\n</cross-session-message>\n\nThis came from another Claude session.\n</system-reminder>';
		expect(operatorPromptText(raw)).toBe('A correction to your brief.');
	});

	it('uses the operator text that follows a reminder', () => {
		expect(operatorPromptText('<system-reminder>ctx</system-reminder>\nFix the board')).toBe(
			'Fix the board'
		);
	});

	it('uses the reminder text without its tags when nothing else is there', () => {
		expect(operatorPromptText('<system-reminder id="a">Plain note')).toBe('Plain note');
	});
});

describe('operatorPromptText — tags inside a reminder', () => {
	const inReminder = (text: string) =>
		operatorPromptText(`<system-reminder>${text}</system-reminder>`);

	it('leaves no tag behind when the text around a removed tag joins into one', () => {
		expect(inReminder('<<b>script>one')).toBe('one');
		expect(inReminder('<<b>i></<b>script>two')).toBe('two');
		expect(inReminder('<scr<b>ipt>three')).toBe('ipt>three');
		expect(inReminder('<a href="x" < b>four</a>')).toBe('four');
	});

	it('keeps signs that open no tag', () => {
		for (const text of [
			'1 < 2, 3 > 2 and a <- b',
			'parse(bytes: Vec<u8>) so it returns Result<T1, E2>',
			'kill --session <session_uuid> to stop it',
			'if a<b2 && c>d then stop'
		]) {
			expect(inReminder(text)).toBe(text);
		}
	});
});

describe('promptHeadline', () => {
	it('names a skill start after the skill folder, never its body heading', () => {
		const raw =
			'Base directory for this skill: /home/unit/.claude/skills/plain-writing\n\n# Plain writing\n\nDawid calls the default';
		expect(promptHeadline(raw)).toBe('plain-writing skill');
		expect(
			promptHeadline(
				'Base directory for this skill: /x/plugins/ask-kit/0.9/plugin/skills/ask-kit-improve/\n\n# Improving kits'
			)
		).toBe('ask-kit-improve skill');
	});
	it('takes the first operator line without a heading marker', () => {
		expect(promptHeadline('<command-name>/x</command-name>\n## Fix the retry\nmore')).toBe(
			'Fix the retry'
		);
		expect(promptHeadline('Fix the retry backoff\nsecond')).toBe('Fix the retry backoff');
	});
	it('ends at the first sentence and drops backticks', () => {
		expect(
			promptHeadline('Where is the `about` parameter set? I need the `ask` tool docs for kits.')
		).toBe('Where is the about parameter set?');
	});
	it('cuts one long line at a word break with an ellipsis', () => {
		const long =
			'investigate why the nightly build of the proxy keeps failing on the arm machine when the cache is cold and the disk is nearly full';
		const out = promptHeadline(long);
		expect(out.endsWith('…')).toBe(true);
		expect(out.length).toBeLessThanOrEqual(81);
		expect(long.startsWith(out.slice(0, -1))).toBe(true);
		expect(out).not.toMatch(/\s…$/);
	});
	it('keeps an abbreviation inside its sentence', () => {
		expect(promptHeadline('Use e.g. the cache page to check hits')).toBe(
			'Use e.g. the cache page to check hits'
		);
	});
	it('is empty when the prompt names nothing', () => {
		expect(promptHeadline(null)).toBe('');
		expect(promptHeadline('')).toBe('');
	});
});

describe('withoutTaggedText', () => {
	it('drops each block up to its next closing tag, and every empty tag', () => {
		expect(withoutTaggedText('<command-name>/x</command-name>fix<br/> it <a>one</b> now')).toBe(
			'fix it  now'
		);
		expect(withoutTaggedText('<mcp:tool><b>in</b> kept <img /></mcp:tool>end')).toBe(
			' kept </mcp:tool>end'
		);
	});

	it('keeps an opening tag that nothing closes, and still drops the empty tags after it', () => {
		expect(withoutTaggedText('use <T> here <br/> please')).toBe('use <T> here  please');
	});

	it('drops a reminder with everything in it, and keeps one that nothing closes', () => {
		const reminder = '<system-reminder source="note">a <b>bold</b> word</system-reminder>';
		expect(withoutTaggedText(`${reminder}Fix the build`)).toBe('Fix the build');
		const open = '<system-reminder source="note">Fix the build';
		expect(withoutTaggedText(open)).toBe(open);
	});

	it('keeps a tag with attributes and a closing tag with no opening one', () => {
		const text = '</p> <a href="/x">link</a>';
		expect(withoutTaggedText(text)).toBe(text);
	});
});

describe('a prompt made of many unfinished tags', () => {
	it('is read at once', () => {
		const reminder = `<system-reminder>${'<a '.repeat(60_000)}</system-reminder>`;
		const started = performance.now();
		expect(operatorPromptText(reminder)).toContain('<a <a');
		operatorPromptText(`<system-reminder><${'a-'.repeat(60_000)}</system-reminder>`);
		operatorPromptText(`<system-reminder>${'<cross-session-message '.repeat(20_000)}`);
		withoutTaggedText('<a>'.repeat(60_000));
		withoutTaggedText('<system-reminder>'.repeat(60_000));
		expect(performance.now() - started).toBeLessThan(500);
	});
});
