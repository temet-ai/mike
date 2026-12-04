/**
 * The one action a capability row's Fix line offers. The row's own `fix` text is a how-to for the
 * person who opens the row; the line names a single thing to do and, where a page exists for it,
 * links there. A row without an entry here shows the first sentence of the proxy's text.
 */
export interface FixAction {
	label: string;
	/** An app route or an API path; `null` when the action is a command to run. */
	href: string | null;
	/** `false` when the proxy's text adds nothing to the label, so the row has no how-to to open. */
	howTo?: boolean;
	/** The how-to the opened row shows instead of the proxy's text, when that text names source files. */
	howToText?: string;
}

const FIX_ACTIONS: Record<string, FixAction> = {
	weasel_intercept: {
		label: 'turn on live correction in Flagging settings',
		href: '/settings/flagging',
		howTo: false
	},
	llm_role_health: {
		label: 'check the steerer model in Steering settings',
		href: '/settings/steering'
	},
	db_cost: { label: 'open the slow statements', href: '/api/db-cost' },
	prompt_cache: { label: 'open Prompt cache', href: '/diagnostics/prompt-cache' },
	thread_protocol: {
		label: 'open Sessions',
		href: '/sessions',
		howToText:
			'Claude Code changed how it sends conversations. Compare a recent request body with what capture expects of a continued conversation, then fix capture before the unlinked requests reach the stored deltas.'
	},
	scheduled_jobs: {
		label: 'open Scheduled jobs',
		href: '/#scheduled-jobs',
		howTo: false
	}
};

export function fixAction(id: string): FixAction | null {
	return FIX_ACTIONS[id] ?? null;
}
