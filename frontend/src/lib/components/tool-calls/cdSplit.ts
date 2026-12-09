/** A command that starts `cd <path> &&` (or `;`) splits into the folder's name and the command after it. */
export interface CdSplit {
	folder: string;
	rest: string;
}

export function cdSplit(command: string): CdSplit | null {
	const match = /^cd\s+(?:"([^"]+)"|'([^']+)'|(\S+))\s*(?:&&|;)\s*([\s\S]+)$/.exec(command);
	if (!match) return null;
	const path = (match[1] ?? match[2] ?? match[3] ?? '').replace(/\/+$/, '');
	const folder = path.split('/').pop() || path;
	return folder ? { folder, rest: match[4]! } : null;
}
