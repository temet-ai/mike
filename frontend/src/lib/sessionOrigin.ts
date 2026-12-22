import { shortSessionId } from './format';
import type { LaunchedFor, SessionLauncher } from './types';

/** Who started a session, in words: "Started by temet-work". */
const LAUNCHER_NAMES: Record<SessionLauncher, string> = {
	person: 'a person',
	mike_spawn: 'mike spawn',
	mike_fleet: 'a mike fleet',
	temet_herdr: 'TemeT',
	temet_work: 'temet-work',
	ask_kit: 'ask-kit',
	mike_job: 'a mike job',
	other_program: 'another program'
};

export function launcherName(launcher: SessionLauncher | null | undefined): string | null {
	return launcher ? (LAUNCHER_NAMES[launcher] ?? launcher.replaceAll('_', ' ')) : null;
}

/** One word or phrase of what a session was started for, and where it leads. */
export type OriginPart =
	| { kind: 'text'; text: string }
	| { kind: 'issue'; text: string; href: `https://${string}` }
	| { kind: 'session'; text: string; sessionId: string }
	| { kind: 'fleet'; text: string };

const ISSUE_RE = /^([\w.-]+)\/([\w.-]+)#(\d+)$/;

function issuePart(issue: string): OriginPart {
	const match = ISSUE_RE.exec(issue);
	if (!match) return { kind: 'text', text: issue };
	const [, owner, repo, number] = match;
	return {
		kind: 'issue',
		text: `${repo}#${number}`,
		href: `https://github.com/${owner}/${repo}/issues/${number}`
	};
}

/**
 * What a session was started for, in the order it reads: the work, its stage and role, then the run or asker.
 * Only a mike fleet's `run_id` names a fleet run; Wright keeps its investigation number there.
 */
export function originParts(
	launcher: SessionLauncher | null | undefined,
	what: LaunchedFor | null | undefined
): OriginPart[] {
	if (!what) return [];
	const parts: OriginPart[] = [];
	const text = (value: string | undefined) => {
		if (value) parts.push({ kind: 'text', text: value });
	};
	text(what.job?.replaceAll('_', ' '));
	if (what.issue) parts.push(issuePart(what.issue));
	text(what.step);
	text(what.stage);
	text(what.role && `(${what.role})`);
	text(what.purpose);
	text(what.program);
	if (what.run_id) {
		parts.push({ kind: launcher === 'mike_fleet' ? 'fleet' : 'text', text: `run ${what.run_id}` });
	}
	text(what.seat && `seat ${what.seat}`);
	if (what.asker) {
		const short = shortSessionId(what.asker);
		parts.push({ kind: 'session', text: `session ${short}`, sessionId: what.asker });
	}
	text(what.kit && `through ${what.kit}`);
	return parts;
}
