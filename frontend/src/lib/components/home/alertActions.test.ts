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
});
