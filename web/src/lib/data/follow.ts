/**
 * Server-sent events read until the thing they tell of is over, picked up where they stopped
 * whenever the connection breaks or the page hides and shows again.
 */
import { device } from '#lib/auth/device.ts';
import { split } from '#lib/stream/client.ts';
import { ParseError } from '#lib/wire/parse.ts';

export interface Following<E> {
	/** where to ask, from wherever the events have got to */
	path(): string;
	parse(data: string): E;
	/** one event; true once there will be no more */
	event(event: E): boolean;
	/** why it cannot be followed right now, or null once it can again */
	problem(why: string | null): void;
}

const DELAYS = [500, 1000, 2000, 5000, 10_000];

export function follow<E>(on: Following<E>): () => void {
	const stopped = new AbortController();
	let abort: AbortController | null = null;
	let wake: (() => void) | null = null;
	let failures = 0;

	const visible = () =>
		new Promise<void>((ok) => {
			if (!document.hidden) return ok();
			wake = ok;
		});
	const shown = () => (document.hidden ? abort?.abort() : wake?.());
	document.addEventListener('visibilitychange', shown);

	async function read(body: ReadableStream<Uint8Array>): Promise<boolean> {
		const reader = body.getReader();
		const text = new TextDecoder();
		let rest = '';
		for (;;) {
			const { done, value } = await reader.read();
			if (done) return false;
			const got = split(rest + text.decode(value, { stream: true }));
			rest = got.rest;
			for (const m of got.messages) {
				try {
					if (on.event(on.parse(m.data))) return true;
				} catch (e) {
					if (!(e instanceof ParseError)) throw e;
					console.warn(`coeus: dropped a message: ${e.message}`);
				}
			}
		}
	}

	async function run() {
		while (!stopped.signal.aborted) {
			await visible();
			if (stopped.signal.aborted) return;
			abort = new AbortController();
			const signal = AbortSignal.any([abort.signal, stopped.signal]);
			try {
				const path = on.path();
				const headers = await device.headers('GET', path);
				const res = await fetch(path, { headers, cache: 'no-store', signal });
				if (res.ok && res.body) {
					failures = 0;
					on.problem(null);
					if (await read(res.body)) return;
				} else on.problem((await res.text()).split('\n')[0] || `${res.status}`);
			} catch (e) {
				if (stopped.signal.aborted) return;
				if (!document.hidden && failures) on.problem(e instanceof Error ? e.message : String(e));
			}
			if (stopped.signal.aborted || document.hidden) continue;
			const delay = DELAYS[Math.min(failures++, DELAYS.length - 1)];
			await new Promise((ok) => setTimeout(ok, delay * (0.75 + Math.random() * 0.5)));
		}
	}

	run().finally(() => document.removeEventListener('visibilitychange', shown));
	return () => {
		stopped.abort();
		wake?.();
	};
}
