import { describe, expect, it } from 'vitest';
import { leaseReport, formatHeartbeat, parseJobsDetail, parseLeaseDetail } from './capabilityJobs';

describe('parseLeaseDetail', () => {
	it('splits this machine and the others into one entry per job', () => {
		const entries = parseLeaseDetail(
			'Machine 90da35a7-760c-49d2-a1dd-1a4be4f48e27 holds judge_worker, rerank_nightly. Another machine holds eval (machine 3c997988-11ae-42ce-a56f-7338323be562, last heartbeat 509 s ago), steerer (machine 3c997988-11ae-42ce-a56f-7338323be562, last heartbeat 29 s ago).'
		);
		expect(entries).toEqual([
			{ job: 'judge_worker', machine: null, heartbeatSeconds: null },
			{ job: 'rerank_nightly', machine: null, heartbeatSeconds: null },
			{ job: 'eval', machine: '3c997988', heartbeatSeconds: 509 },
			{ job: 'steerer', machine: '3c997988', heartbeatSeconds: 29 }
		]);
	});
	it('shows refused and expired roles separately from recorded holders', async () => {
		const detail =
			'Machine abcd holds no role. Another machine holds rerank_nightly (machine 1234, last heartbeat 12 s ago), judge_worker (machine 5678, last heartbeat 810 s ago). Role status: eval is held by nobody; rerank_nightly is lease expired; supply_verdict is not admitted.';
		const { entries, problems } = leaseReport(detail);
		expect(entries.map((e) => e.job)).toEqual(['judge_worker']);
		expect([...problems]).toEqual([
			['eval', 'No holder'],
			['rerank_nightly', 'Lease expired'],
			['supply_verdict', 'Not admitted']
		]);
		const { summarizeCapability } = await import('./capabilitySummary');
		expect(summarizeCapability('llm_worker_lease', detail)).toBe(
			'3 need attention · 0 here · 1 on other machines'
		);
	});

	it('keeps local failures visible without a remote holder', () => {
		const { entries, problems } = leaseReport(
			'Machine abcd holds judge_worker. Another machine holds no role. Role status: judge_worker is stopped.'
		);
		expect(entries).toEqual([]);
		expect(problems.get('judge_worker')).toBe('Worker stopped');
	});

	it('keeps a role whose reason holds digits, colons, slashes, dots and brackets', () => {
		const { problems, reasons, notKnown } = leaseReport(
			'Machine abcd holds no role. Another machine holds no role. Role status: knowledge_embedding is not admitted (the embedder: connection refused (os error 61) at http://127.0.0.1:11434); steerer is stopped.'
		);
		expect([...problems]).toEqual([
			['knowledge_embedding', 'Not admitted'],
			['steerer', 'Worker stopped']
		]);
		expect([...reasons]).toEqual([
			[
				'knowledge_embedding',
				'the embedder: connection refused (os error 61) at http://127.0.0.1:11434'
			]
		]);
		expect(notKnown).toBeNull();
	});

	it.each([
		['last read at 2026-12-17 02:10:00 UTC', 'not known; last read at 2026-12-17 02:10:00 UTC'],
		['not read since this process started', 'not known; not read since this process started']
	])('reads no role from the not-known sentence: %s', (when, notKnown) => {
		const report = leaseReport(
			`Machine abcd holds judge_worker. Another machine holds no role. Role status is not known; ${when}.`
		);
		expect(report.entries.map((e) => e.job)).toEqual(['judge_worker']);
		expect(report.problems.size).toBe(0);
		expect(report.notKnown).toBe(notKnown);
	});

	it('yields nothing for text of another shape', () => {
		expect(parseLeaseDetail('All workers are idle.')).toEqual([]);
	});
});

describe('parseJobsDetail', () => {
	it('reads status, owner and finish time per job and pairs the fix', () => {
		const jobs = parseJobsDetail(
			'Learning promotion: 1 run(s) in a row failed. The latest, finished 2026-12-04 03:30 UTC, exited with code 1. | Weekly learning audit: Machine 0b302364-c161-47e5-8a34-62be46ac12d5 owns this job and runs it; this machine does not. | Lesson file commit: last run finished 2026-12-04 01:30 UTC and succeeded; next 2026-12-05 01:30 UTC',
			'Learning promotion: Run the script by hand.'
		);
		expect(jobs.map((j) => [j.name, j.status, j.machine])).toEqual([
			['Learning promotion', 'failing', null],
			['Weekly learning audit', 'elsewhere', '0b302364'],
			['Lesson file commit', 'ok', null]
		]);
		expect(jobs[0]!.finishedAt).toBe('2026-12-04T03:30:00Z');
		expect(jobs[0]!.fix).toBe('Run the script by hand.');
	});

	it('reads a run that raised an alarm as an alarm, never as failing', () => {
		const detail =
			'Learning promotion: The latest run, finished 2026-12-22 03:30 UTC, raised an alarm (exit code 3) and still wrote its report. Alarm output: edited by hand: /home/op/mike/.claude/rules/mike-lessons.md | Weekly usage audit: 1 run(s) in a row failed. The latest, finished 2026-12-20 06:04 UTC, exited with code 2.';
		expect(parseJobsDetail(detail, '').map((j) => [j.name, j.status])).toEqual([
			['Learning promotion', 'alarm'],
			['Weekly usage audit', 'failing']
		]);
	});

	it('reads a job this machine may not run as not admitted, whatever the reason says', () => {
		const detail =
			'Learning promotion: This machine may not run this job now: machine fenced. | Weekly learning audit: This machine may not run this job now: cannot serve: the last call failed with 401. Machine 0b302364-c161-47e5-8a34-62be46ac12d5 holds it.';
		expect(parseJobsDetail(detail, '').map((j) => [j.name, j.status])).toEqual([
			['Learning promotion', 'not_admitted'],
			['Weekly learning audit', 'not_admitted']
		]);
	});
});

describe('formatHeartbeat', () => {
	it('uses the largest fitting unit', () => {
		expect(formatHeartbeat(29)).toBe('29 s ago');
		expect(formatHeartbeat(509)).toBe('8 min ago');
		expect(formatHeartbeat(44561)).toBe('12 h ago');
		expect(formatHeartbeat(875074)).toBe('10 d ago');
	});
});

describe('summarizeCapability', () => {
	it('reduces paragraph rows to their numbers and leaves short text alone', async () => {
		const { summarizeCapability } = await import('./capabilitySummary');
		expect(
			summarizeCapability(
				'db_cost',
				'6 statement(s) over budget; mike spent 674 DB-seconds per hour over the last 65 min (alarm 900); 214 statements per proxied request; worst: x'
			)
		).toBe('6 over budget · 674 DB-s/h (alarm 900) · 214 statements per request');
		expect(
			summarizeCapability(
				'thread_protocol',
				'Last hour: 335 main and subagent requests, 325 linked to the response they continue. Last day: 86% linked.'
			)
		).toBe('325 of 335 linked, last hour · 86% linked last day');
		expect(summarizeCapability('steering', 'Steering active')).toBeNull();
	});
});
