/** One signed question to the server, its answer checked by the parser it is asked with. */
import { device } from '#lib/auth/device.ts';

/** an answer that is not the one asked for */
export class Unanswered extends Error {
	constructor(
		readonly status: number,
		message: string
	) {
		super(message);
	}
}

export async function get<T>(
	path: string,
	parse: (data: string) => T,
	signal?: AbortSignal
): Promise<T> {
	const headers = await device.headers('GET', path);
	const res = await fetch(path, { headers, cache: 'no-store', signal });
	const body = await res.text();
	if (!res.ok) throw new Unanswered(res.status, body.split('\n')[0] || `${res.status}`);
	return parse(body);
}

export const why = (error: unknown) => (error instanceof Error ? error.message : String(error));

/** `/api/…` with each part escaped */
export const api = (...parts: (string | number)[]) =>
	`/api/${parts.map((p) => encodeURIComponent(p)).join('/')}`;
