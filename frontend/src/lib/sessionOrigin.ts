import { shortSessionId } from './format';
import type { LaunchedFor, SessionLauncher } from './types';

/** Who started a session, in words: "Started by temet-work". A person is the ordinary case and is not named. */
const LAUNCHER_NAMES: Record<Exclude<SessionLauncher, 'person'>, string> = {
	mike_spawn: 'mike spawn',
	mike_fleet: 'a mike fleet',
	temet_herdr: 'TemeT',
	temet_work: 'temet-work',
	ask_kit: 'ask-kit',
	mike_job: 'a mike job',
	other_program: 'another program'
};

export function launcherName(launcher: SessionLauncher | null | undefined): string | null {
	if (!launcher || launcher === 'person') return null;
	return LAUNCHER_NAMES[launcher] ?? launcher.replaceAll('_', ' ');
}

const PURPOSE_WORDS: Record<string, string> = {
	label: 'labelling an issue',
	summary: 'summarising an issue'
};

/** The windows the fleet page offers, in hours. */
const FLEET_WINDOWS = [24, 72, 168, 720];

/** The smallest fleet window that still shows a session last seen then; the largest when none does. */
export function fleetWindowHours(lastSeen: string, now: number): number {
	const hours = (now - Date.parse(lastSeen)) / 3_600_000;
	return FLEET_WINDOWS.find((window) => hours <= window) ?? 720;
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
	text(what.purpose && (PURPOSE_WORDS[what.purpose] ?? what.purpose));
	text(what.program);
	if (what.run_id) {
		parts.push({ kind: launcher === 'mike_fleet' ? 'fleet' : 'text', text: `run ${what.run_id}` });
	}
	text(what.seat && `seat ${what.seat}`);
	if (what.asker) {
		const short = shortSessionId(what.asker);
		parts.push({ kind: 'session', text: `session ${short}`, sessionId: what.asker });
	}
	text(what.kit && `through the ${what.kit} kit`);
	return parts;
}
