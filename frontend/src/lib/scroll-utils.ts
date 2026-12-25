import type { Attachment } from 'svelte/attachments';

export function isAtBottom(
	scrollTop: number,
	scrollHeight: number,
	clientHeight: number,
	threshold = 150
): boolean {
	if (scrollHeight <= clientHeight) return true;
	return scrollHeight - scrollTop - clientHeight <= threshold;
}

/**
 * For a box that scrolls its own text. While it scrolls it can be reached with the keyboard; one that
 * shows all of its text is no stop. `data-more` is set while text is hidden below, so that the box can
 * fade its last lines and a cut text does not look complete.
 */
export const scrollsItsText: Attachment<HTMLElement> = (box) => {
	const fit = () => {
		if (box.scrollHeight > box.clientHeight + 1) box.tabIndex = 0;
		else box.removeAttribute('tabindex');
		box.toggleAttribute('data-more', box.scrollTop + box.clientHeight < box.scrollHeight - 1);
	};
	fit();
	box.addEventListener('scroll', fit, { passive: true });
	const sizes = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(fit);
	for (const watched of [box, ...box.children]) sizes?.observe(watched);
	return () => {
		box.removeEventListener('scroll', fit);
		sizes?.disconnect();
	};
};
