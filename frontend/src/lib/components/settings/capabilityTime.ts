import { formatSastStamp } from '$lib/time';

/** `2026-12-04 19:47 UTC`, `2026-12-04 20:21:46.97 UTC` or `2026-09-29 10:47:45.9+00`. */
const UTC_STAMP =
	/(\d{4}-\d{2}-\d{2})[ T](\d{2}:\d{2})(?::\d{2}(?:\.\d+)?)?(?: UTC|Z|\+00(?::00)?)(?!\w)/g;

/**
 * The capability API writes every time as UTC. Rewrites each stamp to the South African clock the
 * page uses everywhere else: `21:47 SAST` for today, `21:47 SAST, 3 Dec` for another day.
 */
export function localiseUtc(text: string, now: number = Date.now()): string {
	const today = formatSastStamp(new Date(now).toISOString()).split(', ')[1];
	return text.replace(UTC_STAMP, (_all, day: string, clock: string) => {
		const stamp = formatSastStamp(`${day}T${clock}:00Z`);
		const [time, date] = stamp.split(', ');
		return date === today ? time! : stamp;
	});
}
