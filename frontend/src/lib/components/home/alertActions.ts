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
	database_load: { label: 'Open prompt cache and costs', href: '/diagnostics/prompt-cache' }
};

const FALLBACK: AlertAction = { label: 'Open machines', href: '/machines' };

/** The page that resolves an alert; always a real route. */
export function alertAction(fact: Pick<Fact, 'id'>): AlertAction {
	return ACTIONS[fact.id] ?? FALLBACK;
}
