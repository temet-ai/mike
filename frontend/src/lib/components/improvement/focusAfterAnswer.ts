/**
 * Moves the focus on once an answer is given, without scrolling. It leaves the focus alone when the
 * person has gone elsewhere: it moves only from inside `areas`, or when the pressed control is gone.
 */
export function focusAfterAnswer(
	areas: readonly (HTMLElement | null)[],
	target: HTMLElement | null
): void {
	const at = document.activeElement;
	if (at === null || at === document.body || areas.some((area) => area?.contains(at))) {
		target?.focus({ preventScroll: true });
	}
}
