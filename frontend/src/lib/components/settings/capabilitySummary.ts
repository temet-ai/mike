import type { ActorWork } from '$lib/api/capabilities';
import { leaseReport, parseJobsDetail } from './capabilityJobs';

/**
 * One line of facts for a capability row whose API text is a paragraph of machine output: the
 * numbers that say whether the subsystem is healthy. `null` means the text is short enough to show
 * as it is. The full text stays available behind the row's disclosure.
 */
export function summarizeCapability(
	id: string,
	detail: string,
	work?: readonly ActorWork[]
): string | null {
	if (id === 'scoped_work') return work ? summarizeWork(work) : null;
	const line = summarizeRaw(id, detail);
	return line === null ? null : groupThousands(line);
}

function summarizeWork(work: readonly ActorWork[]): string {
	const flagged = work.filter((actor) => actor.problems.length > 0).length;
	const actors = `${work.length} ${work.length === 1 ? 'actor' : 'actors'}`;
	if (flagged === 0) return `${actors} · none needs attention`;
	return `${actors} · ${flagged} ${flagged === 1 ? 'needs' : 'need'} attention`;
}

/** Counts of four digits or more read with a thousands separator: "1000+" is "1,000+". */
export function groupThousands(
	text: string,
	pattern: RegExp = /(?<![\w.,:/-])(\d{4,})(?![\w:/-]|\.\d)/g
): string {
	return text.replace(pattern, (digits) => Number(digits).toLocaleString('en-US'));
}

function summarizeRaw(id: string, detail: string): string | null {
	const n = (pattern: RegExp): string | null => pattern.exec(detail)?.[1] ?? null;
	switch (id) {
		case 'llm_worker_lease': {
			const { entries, problems, notKnown } = leaseReport(detail);
			if (!entries.length && !problems.size && !notKnown) return null;
			const here = entries.filter((e) => e.machine === null).length;
			const parts = [];
			if (notKnown) parts.push('role status not known');
			if (problems.size)
				parts.push(`${problems.size} need${problems.size === 1 ? 's' : ''} attention`);
			if (entries.length) parts.push(`${here} here`, `${entries.length - here} on other machines`);
			return parts.join(' · ');
		}
		case 'scheduled_jobs': {
			const jobs = parseJobsDetail(detail, '');
			if (jobs.length === 0) return null;
			const count = (s: string) => jobs.filter((j) => j.status === s).length;
			const parts = [
				count('failing') > 0 ? `${count('failing')} failing` : null,
				count('alarm') > 0 ? `${count('alarm')} raised an alarm` : null,
				count('ok') > 0 ? `${count('ok')} succeeded` : null,
				count('elsewhere') > 0 ? `${count('elsewhere')} run elsewhere` : null,
				count('not_admitted') > 0 ? `${count('not_admitted')} not admitted` : null
			].filter((p): p is string => p !== null);
			return parts.join(' · ');
		}
		case 'db_cost': {
			const over = n(/^(\d+) statement/);
			const secs = n(/spent (\d+) DB-seconds per hour/);
			const alarm = n(/\(alarm (\d+)\)/);
			const per = n(/(\d+) statements per proxied request/);
			if (over === null || secs === null) return null;
			return `${over} over budget · ${secs} DB-s/h${alarm ? ` (alarm ${alarm})` : ''}${per ? ` · ${per} statements per request` : ''}`;
		}
		case 'prompt_cache': {
			const mike =
				/mike's own edits broke the prompt cache (\d+) time\(s\) and rewrote ([\d.]+[kM]?) tokens/.exec(
					detail
				);
			const cc = /Claude Code's own changes caused (\d+)/.exec(detail);
			const resumes = n(/(\d+) resume\(s\)/);
			if (!mike) return null;
			return `${mike[1]} breaks by mike (${mike[2]} tokens)${cc ? ` · ${cc[1]} by Claude Code` : ''}${resumes ? ` · ${resumes} resumes` : ''}, last 24 h`;
		}
		case 'thread_protocol': {
			const total = n(/(\d+) main and subagent requests/);
			const linked = n(/(\d+) linked/);
			const day = n(/Last day: (\d+% linked)/);
			if (total === null || linked === null) return null;
			return `${linked} of ${total} linked, last hour${day ? ` · ${day} last day` : ''}`;
		}
		case 'thread_delta_correction': {
			const fixed = n(/Corrected (\d+) requests/);
			const removed = n(/deleted (\d+) removed rows/);
			if (fixed === null) return null;
			return `${Number(fixed).toLocaleString('en-GB')} corrected${removed ? ` · ${Number(removed).toLocaleString('en-GB')} rows removed` : ''}`;
		}
		case 'project_knowledge': {
			const embedded = n(/^(\S+) sources embedded/);
			const pending = n(/, (\d+) pending/);
			const failed = n(/(\d+) with recorded failures/);
			if (embedded === null) return null;
			return `${embedded} embedded · ${pending ?? '0'} pending · ${failed ?? '0'} failed`;
		}
		case 'remote_control_link': {
			const linked = n(/^(\d+) of/);
			const total = n(/of (\d+) Remote Control/);
			return linked && total ? `${linked} of ${total} linked, last 24 h` : null;
		}
		case 'llm_role_health': {
			const role = /(\S+) is switched on but has made no LLM call in the last (\d+) days/.exec(
				detail
			);
			return role ? `${role[1]}: no LLM call in ${role[2]} days` : null;
		}
		case 'memory_keeper': {
			const rebuilt = n(/rebuilt (\d+) cards/);
			return rebuilt !== null ? `Last pass rebuilt ${rebuilt} cards` : null;
		}
		default:
			return null;
	}
}

/**
 * What an opened row adds under its headline: the headline's own numbers are not repeated. Rows
 * without an entry show the full text.
 */
export function openDetail(id: string, detail: string): string {
	// Prose can hold years and ids, so only counts that say what they count are grouped.
	return groupThousands(
		openDetailRaw(id, detail),
		/\b(\d{4,})(?=\+| sources| tables| rows| requests)/g
	);
}

function openDetailRaw(id: string, detail: string): string {
	if (id !== 'thread_protocol') return detail;
	const n = (pattern: RegExp): string | null => pattern.exec(detail)?.[1] ?? null;
	const problems = detail.includes('Last hour:') ? (detail.split(/\.?\s*Last hour:/)[0] ?? '') : '';
	const found = problems
		.split('; ')
		.map((p) => p.trim())
		.filter((p) => p !== '')
		.map((p) => {
			const unthreaded = /^(\d+) tool-loop request/.exec(p);
			return unthreaded ? `${unthreaded[1]} without a thread` : p;
		});
	const continues = n(/(\d+) continues/);
	const resends = n(/(\d+) full re-sends/);
	const parts = [
		...found,
		continues !== null ? `${continues} continues` : null,
		resends !== null ? `${resends} full re-sends` : null
	].filter((p): p is string => p !== null);
	return parts.length > 0 ? parts.join(' · ') : detail;
}
