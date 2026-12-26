/**
 * `$app/state` and `$app/navigation` for a page test: `goto` moves the reactive URL, so a page that
 * keeps its choices in the URL behaves as it does in the app. Mock both modules with it:
 *
 *     vi.mock('$app/state', async () => await import('$lib/test-support/navigation.svelte'));
 *     vi.mock('$app/navigation', async () => await import('$lib/test-support/navigation.svelte'));
 */
let url = $state.raw(new URL('http://localhost/'));
let params = $state.raw<Record<string, string>>({});

export const page = {
	get url() {
		return url;
	},
	get params() {
		return params;
	}
};

export async function goto(to: string | URL): Promise<void> {
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- replaced whole, never changed
	url = new URL(String(to), url);
}

/** Opens a page at a path, with the parameters its route would have. */
export function openAt(path: string, routeParams: Record<string, string> = {}): void {
	params = routeParams;
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- replaced whole, never changed
	url = new URL(path, 'http://localhost');
}
