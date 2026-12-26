import { resolve } from '$app/paths';
import type { ResolvedPathname } from '$app/types';
import { searchOf } from '$lib/decisions/links';
import { resolvedPathWithSearch } from '$lib/resolveHref';

export interface CheckChoice {
	point?: string | null;
	session?: string | null;
}

/** The page that draws a check, with what was chosen on it. */
export function checksHref({ point, session }: CheckChoice = {}): ResolvedPathname {
	return resolvedPathWithSearch(resolve('/decisions/check'), searchOf({ point, session }));
}

export function checkHref(key: string): ResolvedPathname {
	return resolve('/decisions/check/[key]', { key });
}
