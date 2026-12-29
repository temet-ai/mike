import { describe, expect, it } from 'vitest';
import { alertAction } from './alertActions';

describe('alertAction', () => {
	const table: [string, string, string][] = [
		['persistence', 'Open database setup', '/settings/setup#setup-database'],
		['semantic_recall', 'Open embedding settings', '/settings/embedding'],
		['steering_failures', 'Open steering settings', '/settings/steering#steerer'],
		['link:steering', 'Open steering settings', '/settings/steering#steerer'],
		['capture_gap', 'Open setup checks', '/settings/setup#checks'],
		['claude_account', 'Open machines', '/machines'],
		['llm_credit', 'Open integrations', '/settings/integrations'],
		['worker_role', 'Open workers', '/settings/workers'],
		['side_calls', 'Open settings', '/settings'],
		['restart_pending', 'Open settings', '/settings'],
		['database_load', 'Open prompt cache and costs', '/diagnostics/prompt-cache']
	];
	it.each(table)('maps %s', (id, label, href) => {
		expect(alertAction({ id })).toEqual({ label, href });
	});
	it('falls back to the machines page for any other id', () => {
		expect(alertAction({ id: 'something_new' })).toEqual({
			label: 'Open machines',
			href: '/machines'
		});
	});
	it.each([
		['job_failing', 'Open the job', '/machines#failing-job-0193a1b2-learning_promote'],
		['worker_failing', 'Open the worker', '/machines#failing-worker-0193a1b2-memory_keeper']
	])('opens the address a %s fact brings', (id, label, href) => {
		expect(alertAction({ id, href })).toEqual({ label, href });
	});
	it('takes the address over the page known for the id', () => {
		expect(alertAction({ id: 'worker_role', href: '/machines#mac' })).toEqual({
			label: 'Open workers',
			href: '/machines#mac'
		});
	});
	it('falls back to the machines page when a failing fact brings no address', () => {
		expect(alertAction({ id: 'job_failing' }).href).toBe('/machines');
	});
});
