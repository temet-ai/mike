export interface ResultImage {
	src: string;
	/** Short type such as "PNG", from the block's media type or the data's first bytes. */
	type: string;
	bytes: number;
}

const SNIFF: Array<[prefix: string, mediaType: string]> = [
	['iVBOR', 'image/png'],
	['/9j/', 'image/jpeg'],
	['UklGR', 'image/webp'],
	['R0lGOD', 'image/gif']
];

function isRecord(value: unknown): value is Record<string, unknown> {
	return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function imageOf(block: unknown): ResultImage | null {
	if (!isRecord(block) || block.type !== 'image' || !isRecord(block.source)) return null;
	const { data, media_type: declared, type } = block.source;
	if (type !== 'base64' || typeof data !== 'string' || data.length === 0) return null;
	const mediaType =
		typeof declared === 'string' && declared.startsWith('image/')
			? declared
			: (SNIFF.find(([prefix]) => data.startsWith(prefix))?.[1] ?? 'image/png');
	const padding = data.endsWith('==') ? 2 : data.endsWith('=') ? 1 : 0;
	return {
		src: `data:${mediaType};base64,${data}`,
		type: mediaType.slice('image/'.length).toUpperCase(),
		bytes: Math.floor((data.length * 3) / 4) - padding
	};
}

/** Splits a tool result into its base64 image blocks and whatever else it holds (null when nothing else). */
export function splitResultImages(content: unknown): { images: ResultImage[]; rest: unknown } {
	if (!Array.isArray(content)) return { images: [], rest: content };
	const images: ResultImage[] = [];
	const others: unknown[] = [];
	for (const block of content) {
		const image = imageOf(block);
		if (image) images.push(image);
		else others.push(block);
	}
	return { images, rest: others.length > 0 ? others : null };
}

export function formatImageBytes(bytes: number): string {
	if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
	return `${Math.max(1, Math.round(bytes / 1024))} KB`;
}
