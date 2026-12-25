/**
 * One job read from its log: the report the server makes of it and every line so far, followed
 * while the job runs. The last few stay, so a log left and opened again stands where it was.
 */
import { parseLogEvent, parseLogPage, parseReport } from '#lib/wire/parse-more.ts';
import type { JobReport, LogLine } from '#lib/wire/types.ts';
import { follow } from './follow.ts';
import { api, get, Unanswered, why } from './get.ts';

const MOST = 6;
const RETRY = 3000;

export class Job {
	report = $state.raw<JobReport | null>(null);
	/** every line read, in a list that only grows; `count` says when it did */
	readonly lines: LogLine[] = [];
	count = $state(0);
	/** nothing more will come */
	over = $state(false);
	/** the first lines are here, or there are none */
	ready = $state(false);
	problem = $state<string | null>(null);
	/** the machine keeps no such job */
	gone = $state(false);

	private readers = 0;
	private stop: (() => void) | null = null;

	constructor(
		private host: string,
		private id: number
	) {}

	/** reads the job for as long as someone looks; the answer says they left */
	open(): () => void {
		if (this.readers++ === 0 && !this.over) this.stop = this.read();
		return () => {
			if (--this.readers > 0) return;
			this.stop?.();
			this.stop = null;
		};
	}

	private read(): () => void {
		const left = new AbortController();
		const base = api('machines', this.host, 'jobs', this.id);
		let unfollow: (() => void) | null = null;

		const report = async () => {
			this.report = await get(base, parseReport, left.signal);
		};
		const lines = async () => {
			const page = await get(`${base}/log?from=${this.lines.length}`, parseLogPage, left.signal);
			this.add(page.lines);
			this.ready = true;
			return page.live;
		};
		const start = async () => {
			for (;;) {
				try {
					const [live] = await Promise.all([lines(), report()]);
					// it may have ended after it told how it was and before it sent its last lines
					if (!live && this.report?.job.state.kind === 'running') await report();
					this.problem = null;
					if (left.signal.aborted) return;
					if (live) unfollow = this.follow(base);
					else this.over = true;
					return;
				} catch (error) {
					if (left.signal.aborted) return;
					this.problem = why(error);
					if (error instanceof Unanswered && error.status === 404) {
						this.gone = true;
						return;
					}
				}
				await new Promise((ok) => setTimeout(ok, RETRY));
				if (left.signal.aborted) return;
			}
		};
		void start();
		return () => {
			left.abort();
			unfollow?.();
		};
	}

	private follow(base: string) {
		return follow({
			path: () => `${base}/log/live?from=${this.lines.length}`,
			parse: parseLogEvent,
			event: (e) => {
				switch (e.kind) {
					case 'lines':
						// lines sent twice across a reconnect are known by their number
						this.add(e.lines.slice(Math.max(0, this.lines.length - (e.next - e.lines.length))));
						return false;
					case 'report':
						this.report = e.report;
						return false;
					case 'ended':
						this.over = true;
						return true;
					case 'expired':
						return true;
				}
			},
			problem: (text) => (this.problem = text)
		});
	}

	private add(lines: LogLine[]) {
		for (const line of lines) this.lines.push(line);
		this.count = this.lines.length;
	}
}

const all = new Map<string, Job>();

export function job(host: string, id: number): Job {
	const key = `${host}/${id}`;
	const known = all.get(key) ?? new Job(host, id);
	all.delete(key);
	all.set(key, known);
	if (all.size > MOST) all.delete(all.keys().next().value!);
	return known;
}
