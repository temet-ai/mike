import { goto } from '$app/navigation';
import { resolve } from '$app/paths';
import type { ResolvedPathname } from '$app/types';
import type { RecordShow, WindowDays } from '$lib/api/decisions';
import { resolvedPathWithSearch } from '$lib/resolveHref';
import { DEFAULT_DAYS } from './format';

export type PointTab = 'overview' | 'evidence' | 'learning' | 'questions' | 'decisions';

export const POINT_TABS: readonly { value: PointTab; label: string }[] = [
	{ value: 'overview', label: 'Overview' },
	{ value: 'evidence', label: 'Evidence' },
	{ value: 'learning', label: 'Learning' },
	{ value: 'questions', label: 'Questions' },
	{ value: 'decisions', label: 'Decisions' }
];

export const SHOWS: readonly { value: RecordShow; label: string }[] = [
	{ value: 'all', label: 'All' },
	{ value: 'wrong', label: 'Wrong' },
	{ value: 'failed', label: 'Failed' },
	{ value: 'unlabelled', label: 'Unlabelled' }
];

/** A query string without the parameters that hold their usual value. */
export function searchOf(values: Record<string, string | null | undefined>): string {
	const params = new URLSearchParams();
	for (const [key, value] of Object.entries(values)) if (value) params.set(key, value);
	const text = params.toString();
	return text === '' ? '' : `?${text}`;
}

const daysParam = (days: WindowDays) => (days === DEFAULT_DAYS ? null : String(days));

/** Puts the reader's choice in the URL. A choice made while the last one is on its way replaces it. */
export function replaceUrl(href: ResolvedPathname): void {
	// eslint-disable-next-line svelte/no-navigation-without-resolve -- the type says it is resolved
	goto(href, { replace: true, reset: false }).catch(() => {
		// SvelteKit rejects a navigation that a newer one overtook.
	});
}

export function listHref(days: WindowDays = DEFAULT_DAYS): ResolvedPathname {
	return resolvedPathWithSearch(resolve('/decisions'), searchOf({ days: daysParam(days) }));
}

export function retiredHref(): ResolvedPathname {
	return resolvedPathWithSearch(resolve('/decisions'), '?view=retired');
}

export function pointHref(
	point: string,
	options: { days?: WindowDays; tab?: PointTab; show?: RecordShow; hash?: string } = {}
): ResolvedPathname {
	const { days = DEFAULT_DAYS, tab, show, hash } = options;
	const search = searchOf({
		days: daysParam(days),
		tab: tab === 'overview' && hash === undefined ? null : tab,
		show: show === 'all' ? null : show
	});
	return resolvedPathWithSearch(
		resolve('/decisions/[point]', { point }),
		`${search}${hash === undefined ? '' : `#${hash}`}`
	);
}

export function recordHref(
	point: string,
	id: number,
	options: { days?: WindowDays; show?: RecordShow } = {}
): ResolvedPathname {
	const { days = DEFAULT_DAYS, show } = options;
	return resolvedPathWithSearch(
		resolve('/decisions/[point]/[record]', { point, record: String(id) }),
		searchOf({ days: daysParam(days), show: show === 'all' ? null : show })
	);
}
