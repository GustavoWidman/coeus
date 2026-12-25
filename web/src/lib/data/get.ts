/** One signed question to the server, its answer checked by the parser it is asked with. */
import { device } from '#lib/auth/device.ts';
import { heard } from '#lib/stream/client.ts';
import { ParseError } from '#lib/wire/parse.ts';

/** an answer that is not the one asked for, and why in words to put on the screen */
export class Unanswered extends Error {
	constructor(
		readonly status: number,
		message: string
	) {
		super(message);
	}
}

/** a refusal in the server's own words, where it was the server that refused and had any */
export function refusal({ status, headers }: Response, body: string) {
	const text = headers.get('content-type')?.startsWith('text/plain') ? body.split('\n')[0] : '';
	const said =
		status === 401
			? 'this device is signed out'
			: text || (status >= 500 ? 'no machine answers' : `the server answered ${status}`);
	return new Unanswered(status, said);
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
	if (!res.ok) throw refusal(res, body);
	return parse(body);
}

/** what went wrong with a question, in words to put on the screen */
export function why(error: unknown): string {
	if (error instanceof Unanswered) return error.message;
	if (error instanceof ParseError) return 'the answer makes no sense to this version of the app';
	return navigator.onLine ? 'the server cannot be reached' : 'this device is offline';
}

/** `/api/…` with each part escaped */
export const api = (...parts: (string | number)[]) =>
	`/api/${parts.map((p) => encodeURIComponent(p)).join('/')}`;
