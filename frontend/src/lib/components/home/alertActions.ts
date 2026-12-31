import type { Fact } from '$lib/api/state';

export interface AlertAction {
	label: string;
	href: string;
}

const ACTIONS: Record<string, AlertAction> = {
	persistence: { label: 'Open database setup', href: '/settings/setup#setup-database' },
	semantic_recall: { label: 'Open embedding settings', href: '/settings/embedding' },
	steering_failures: { label: 'Open steering settings', href: '/settings/steering#steerer' },
	'link:steering': { label: 'Open steering settings', href: '/settings/steering#steerer' },
	capture_gap: { label: 'Open setup checks', href: '/settings/setup#checks' },
	claude_account: { label: 'Open machines', href: '/machines' },
	llm_credit: { label: 'Open integrations', href: '/settings/integrations' },
	worker_role: { label: 'Open workers', href: '/settings/workers' },
	side_calls: { label: 'Open settings', href: '/settings' },
	restart_pending: { label: 'Open settings', href: '/settings' },
	database_load: { label: 'Open prompt cache and costs', href: '/diagnostics/prompt-cache' }
};

const FALLBACK: AlertAction = { label: 'Open machines', href: '/machines' };

/** What the link says for a fact that brings its own address. */
const OWN_ADDRESS: Record<string, string> = {
	job_failing: 'Open the job',
	worker_failing: 'Open the worker'
};

/** The page that resolves a fact: the address it brings, else the page for its id. */
export function alertAction(fact: Pick<Fact, 'id' | 'href'>): AlertAction {
	const known = ACTIONS[fact.id] ?? FALLBACK;
	if (!fact.href) return known;
	return { label: OWN_ADDRESS[fact.id] ?? known.label, href: fact.href };
}
