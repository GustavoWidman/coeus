/** One signed question to the server, its answer checked by the parser it is asked with. */
import { device } from '#lib/auth/device.ts';
import { heard } from '#lib/stream/client.ts';

/** an answer that is not the one asked for */
export class Unanswered extends Error {
	constructor(
		readonly status: number,
		message: string
	) {
		super(message);
	}
}

/** how long the server may say nothing, while it asks a machine or sends what it said */
const PATIENCE = 30_000;

export async function get<T>(
	path: string,
	parse: (data: string) => T,
	left?: AbortSignal
): Promise<T> {
	const headers = await device.headers('GET', path);
	const late = new AbortController();
	const signal = left ? AbortSignal.any([left, late.signal]) : late.signal;
	let res: Response;
	let body = '';
	try {
		res = await heard(fetch(path, { headers, cache: 'no-store', signal }), late, PATIENCE);
		const reader = res.body?.getReader();
		const text = new TextDecoder();
		while (reader) {
			const { done, value } = await heard(reader.read(), late, PATIENCE);
			if (done) break;
			body += text.decode(value, { stream: true });
		}
	} catch (error) {
		throw late.signal.aborted ? new Unanswered(0, 'no answer in 30 seconds') : error;
	}
	if (!res.ok) throw new Unanswered(res.status, body.split('\n')[0] || `${res.status}`);
	return parse(body);
}

export const why = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** `/api/…` with each part escaped */
export const api = (...parts: (string | number)[]) =>
	`/api/${parts.map((p) => encodeURIComponent(p)).join('/')}`;
