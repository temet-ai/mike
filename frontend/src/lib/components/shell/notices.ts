import type { Fact, MikeState } from '$lib/api/state';

export interface NoticeLists {
	/** What affects sessions. */
	alerts: Fact[];
	/** Everything else that is wrong. */
	notices: Fact[];
}

/** Two facts can share an id, such as one LLM link each. */
export const noticeKey = (fact: Fact): string => `${fact.id}:${fact.detail}`;

/** The facts to show, in the order they were sent: only known ones, and each once. */
export function noticeLists(state: Pick<MikeState, 'alerts' | 'notices'>): NoticeLists {
	const seen: string[] = [];
	const known = (facts: Fact[]): Fact[] =>
		facts.filter((fact) => {
			const key = noticeKey(fact);
			if (!fact.known || seen.includes(key)) return false;
			seen.push(key);
			return true;
		});
	return { alerts: known(state.alerts), notices: known(state.notices) };
}

/** Notices whose words begin with their own title, which the list already shows above them. */
const STARTS_WITH_ITS_TITLE = ['link', 'link:steering', 'worker_role'];

export function noticeWords(fact: Fact): string {
	const title = `${fact.label} `;
	return STARTS_WITH_ITS_TITLE.includes(fact.id) && fact.detail.startsWith(title)
		? fact.detail.slice(title.length)
		: fact.detail;
}
