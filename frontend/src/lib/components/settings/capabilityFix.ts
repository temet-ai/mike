/**
 * The one action a capability row's Fix line offers. The row's own `fix` text is a how-to for the
 * person who opens the row; the line names a single thing to do and, where a page exists for it,
 * links there. A row without an entry here shows the first sentence of the proxy's text.
 */
export interface FixAction {
	label: string;
	/** An app route; `null` when the action is the row's own how-to, which the Fix line opens. */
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
	db_cost: {
		label: 'run EXPLAIN on the worst statement',
		href: null,
		howToText:
			'Run EXPLAIN (ANALYZE, BUFFERS, IO) on the worst statement, shown below, and fix its plan, its poll rate or its cache. The budgets are the [db_cost] section of config.toml.'
	},
	prompt_cache: { label: 'open Prompt cache', href: '/diagnostics/prompt-cache' },
	thread_protocol: {
		label: 'compare a recent request body with what capture expects',
		href: null,
		howToText:
			'Claude Code changed how it sends conversations: a continued conversation now carries only its new messages and a previous_message_id. Check a request without a thread against that, then fix capture before the unlinked requests reach the stored deltas.'
	},
	scoped_work: { label: 'open Workers', href: '/settings/workers', howTo: false },
	scheduled_jobs: {
		label: 'open Scheduled jobs',
		href: '/#scheduled-jobs',
		howTo: false
	}
};

export function fixAction(id: string): FixAction | null {
	return FIX_ACTIONS[id] ?? null;
}
