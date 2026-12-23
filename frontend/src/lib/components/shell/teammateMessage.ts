import { taggedBlocks, type TaggedBlock } from '$lib/taggedBlocks';

export interface TeammateMessage {
	teammateId: string;
	summary: string | null;
	text: string;
}

const ATTR_RE = /(?<![\w-])([\w-]+)\s*=\s*"([^"]*)"/g;

function wholeMessages(userPrompt: string, name: string): TaggedBlock[] {
	return taggedBlocks(userPrompt, name).filter((block) => block.closed);
}

function parseAttrs(raw: string): Record<string, string> {
	const attrs: Record<string, string> = {};
	for (const m of raw.matchAll(ATTR_RE)) {
		const key = m[1];
		const value = m[2];
		if (key === undefined || value === undefined) continue;
		attrs[key] = value;
	}
	return attrs;
}

export function parseTeammateMessages(userPrompt: string): TeammateMessage[] {
	const out: TeammateMessage[] = [];
	for (const message of wholeMessages(userPrompt, 'teammate-message')) {
		const attrs = parseAttrs(message.attributes);
		out.push({
			teammateId: attrs['teammate_id'] ?? 'unknown',
			summary: attrs['summary'] ?? null,
			text: message.body.trim()
		});
	}
	return out;
}

function firstLineOf(text: string): string {
	const nl = text.indexOf('\n');
	return (nl === -1 ? text : text.slice(0, nl)).trim();
}

export function teammateMessagePreview(messages: TeammateMessage[]): string {
	const first = messages[0];
	if (!first) return '';
	const rest = messages.slice(1);
	const body = first.summary ?? firstLineOf(first.text);
	const suffix = rest.length > 0 ? ` (+${rest.length} more)` : '';
	return `${first.teammateId}: ${body.length > 0 ? body : '(empty message)'}${suffix}`;
}

/**
 * Messages another session (or mike) pushed into this one: the `<cross-session-message>` envelopes
 * and Claude Code's `<teammate-message>` ones, with who sent each.
 */
export function parseIncomingMessages(userPrompt: string): Array<{ from: string; text: string }> {
	const out: Array<{ from: string; text: string }> = [];
	for (const message of wholeMessages(userPrompt, 'cross-session-message')) {
		const attrs = parseAttrs(message.attributes);
		out.push({
			from: attrs['from-name'] ?? attrs['from'] ?? 'another session',
			text: message.body.trim()
		});
	}
	for (const message of parseTeammateMessages(userPrompt))
		out.push({ from: message.teammateId, text: message.text });
	return out;
}
