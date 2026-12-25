import { afterEach, beforeEach, describe, expect, test, vi } from 'vitest';
import { SILENCE, answer, split, told } from './client.ts';

describe('split', () => {
	test('reads each message with its id and data', () => {
		const { messages, rest } = split(
			'id: a.1\nevent: machine\ndata: {"x":1}\n\nid: a.2\nevent: progress\ndata: {"x":2}\n\n'
		);
		expect(messages).toEqual([
			{ id: 'a.1', data: '{"x":1}' },
			{ id: 'a.2', data: '{"x":2}' }
		]);
		expect(rest).toBe('');
	});

	test('keeps an unfinished message for the next read', () => {
		const first = split('id: a.1\ndata: {"x":1}\n\nid: a.2\nda');
		expect(first.messages).toEqual([{ id: 'a.1', data: '{"x":1}' }]);
		const second = split(first.rest + 'ta: {"x":2}\n\n');
		expect(second.messages).toEqual([{ id: 'a.2', data: '{"x":2}' }]);
	});

	test('skips comments, such as the heartbeat', () => {
		expect(split(':\n\n').messages).toEqual([]);
	});

	test('joins data lines, takes CRLF, and leaves a message without an id unnamed', () => {
		expect(split('data: a\r\ndata: b\r\n\r\n').messages).toEqual([{ id: null, data: 'a\nb' }]);
	});
});

describe('answer', () => {
	const h = (o: Record<string, string> = {}) => new Headers(o);

	test('opens on success and sends a refused session to sign in', () => {
		expect(answer(200, h())).toBe('open');
		expect(answer(401, h())).toBe('refused');
	});

	test('reads a 530, or the offline Worker marked 503, as every host down', () => {
		expect(answer(530, h())).toBe('down');
		expect(answer(503, h({ 'coeus-offline': '1' }))).toBe('down');
	});

	test('takes any other failure for this request alone', () => {
		expect(answer(503, h())).toBe('failed');
		expect(answer(502, h())).toBe('failed');
	});
});

describe('told', () => {
	beforeEach(() => void vi.useFakeTimers());
	afterEach(() => void vi.useRealTimers());

	/** a stream that breaks off when it is aborted, as a response's body does */
	function stream() {
		const abort = new AbortController();
		let out: ReadableStreamDefaultController<Uint8Array>;
		const body = new ReadableStream<Uint8Array>({ start: (c) => void (out = c) });
		abort.signal.addEventListener('abort', () => out.error(abort.signal.reason));
		const say = (text: string) => out.enqueue(new TextEncoder().encode(text));
		return { say, abort, messages: told(body, abort) };
	}

	test('hands on what comes, and the heartbeat keeps it open', async () => {
		const { say, abort, messages } = stream();
		for (let beat = 0; beat < 4; beat++) {
			const next = messages.next();
			await vi.advanceTimersByTimeAsync(15_000);
			say(beat < 3 ? ':\n\n' : 'data: 1\n\n');
			expect((await next).value).toEqual(beat < 3 ? [] : [{ id: null, data: '1' }]);
		}
		expect(abort.signal.aborted).toBe(false);
	});

	test('takes a connection that says nothing for gone', async () => {
		const { say, abort, messages } = stream();
		say(':\n\n');
		await messages.next();
		const next = expect(messages.next()).rejects.toThrow();
		await vi.advanceTimersByTimeAsync(SILENCE);
		expect(abort.signal.aborted).toBe(true);
		await next;
	});
});
