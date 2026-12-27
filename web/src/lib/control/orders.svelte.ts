/**
 * Orders for the machines. The public site takes none: they go to a serving host's tailnet
 * address, the one that signs devices in, and each is signed over its own words, so nothing
 * between here and there can change or repeat one.
 */
import { b64url, device } from '#lib/auth/device.ts';
import { moment, short } from '#lib/derive/format.ts';
import { fleet } from '#lib/stream/fleet.svelte.ts';
import { now } from '#lib/time/now.svelte.ts';
import type { Said } from './acts.svelte.ts';
import type {
	ControlAction,
	ControlOutcome,
	ControlRequest,
	ControlSource,
	DeploymentRow,
	Hello,
	Hostname,
	JobCard,
	OrderId,
	SourceView
} from '#lib/wire/types.ts';

let hello = $state.raw<Hello | null>(null);
let asking: Promise<void> | null = null;

async function greet() {
	try {
		const res = await fetch('/api/hello', { cache: 'no-store' });
		if (res.ok) hello = await res.json();
	} catch {}
}

/** asks whether the fleet takes orders from the app at all */
export const ask = () => (asking ??= greet().finally(() => (asking = null)));

export const orders = {
	/** the app offers orders only where they are taken */
	get on() {
		return hello?.control ?? false;
	},
	/** the answer is in */
	get known() {
		return hello !== null;
	}
};

/** finding the newest commit of a branch is a git fetch on one of the machines */
const PATIENCE = 75_000;

const OFF = 'Orders go over the tailnet. Turn on Tailscale and try again.';
const BARRED =
	'Orders go over the tailnet, and this browser keeps coeus off it. Allow local network access for this site and try again.';

/** the address that takes an order now; a simulated fleet takes them where its page is */
async function door(): Promise<string> {
	if (!hello) await ask();
	if (hello?.signin.length === 0) return '';
	const { access, ping } = await import('#lib/auth/signin.ts');
	const via = await ping(hello?.signin ?? []);
	if (!via) throw new Error((await access())?.state === 'denied' ? BARRED : OFF);
	return via;
}

async function send(
	request: ControlRequest
): Promise<{ host: Hostname; outcome: ControlOutcome }[]> {
	// loaded before the order goes out: past that, nothing may keep its answer from being read
	const [via, { parseReply }] = await Promise.all([door(), import('#lib/wire/parse-more.ts')]);
	const body = JSON.stringify(request);
	const digest = b64url(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(body)));
	const path = `/control?body=${digest}`;
	const headers = await device.headers('POST', path);
	let res: Response;
	try {
		res = await fetch(via + path, {
			method: 'POST',
			headers: { ...headers, 'content-type': 'application/json' },
			body,
			cache: 'no-store',
			signal: AbortSignal.timeout(PATIENCE)
		});
	} catch {
		throw new Error('The order went out and nothing answered. Look before sending it again.');
	}
	const text = await res.text();
	if (!res.ok) {
		const why = text.split('\n')[0] || `the server answered ${res.status}`;
		throw new Error(`Not sent: ${why}.`);
	}
	return parseReply(text).results;
}

/** what came of an order on one machine; one that came to nothing is thrown */
function say(host: string, outcome: ControlOutcome): string {
	switch (outcome.kind) {
		case 'started':
			return `job ${outcome.job} started on ${host}`;
		case 'queued':
			return `job ${outcome.job} waits on ${host} behind job ${outcome.behind}`;
		case 'withdrawn':
			return `job ${outcome.job} taken off ${host}'s queue`;
		case 'stopping':
			return `stopping job ${outcome.job} on ${host}`;
		case 'too_late':
			throw new Error(`Job ${outcome.job} already changes ${host}, so it runs to its end.`);
		case 'nothing':
			throw new Error(`${host} has nothing to do.`);
		case 'looked_up':
			return `${host} catches up with ${short(outcome.rev)}`;
		case 'rebooting':
			return `${host} is rebooting`;
		case 'frozen':
			return `${host} is frozen until ${moment(outcome.until, now.ms)}`;
		case 'thawed':
			return `${host} takes deployments again`;
		case 'refused':
			throw new Error(`${host} refused: ${outcome.detail}`);
		case 'unreachable':
			throw new Error(`${host} is out of reach: ${outcome.detail}`);
	}
}

/** one line for all of them: how many took it, and the first that did not */
async function tell(request: ControlRequest): Promise<Said> {
	const results = await send(request);
	if (results.length === 1) return { text: say(results[0].host, results[0].outcome) };
	const said: string[] = [];
	const failed: string[] = [];
	for (const { host, outcome } of results) {
		try {
			said.push(say(host, outcome));
		} catch (error) {
			failed.push((error as Error).message);
		}
	}
	if (!said.length) throw new Error(failed[0]);
	return failed.length
		? { text: `Ordered on ${said.length} of ${results.length}. ${failed[0]}`, partly: true }
		: { text: `ordered on ${results.length} machines` };
}

/** a new order's id, drawn before it is sent so that it can be sent again and stay one order */
export const draw = () =>
	[...crypto.getRandomValues(new Uint8Array(8))]
		.map((b) => b.toString(16).padStart(2, '0'))
		.join('') as OrderId;

export async function reboot(host: Hostname) {
	const said = await tell({ kind: 'reboot', host });
	fleet.rebooting(host, now.ms);
	return said;
}
export const freeze = (host: Hostname, minutes: number, reason: string | null) =>
	tell({ kind: 'freeze', host, minutes, reason });
export const thaw = (host: Hostname) => tell({ kind: 'thaw', host });
export const catchUp = (host: Hostname) => tell({ kind: 'catch_up', host });
export const cancel = (host: Hostname, job: number) => tell({ kind: 'cancel', host, job });

/** the app cannot send a working tree, which only the machine it is on has */
export const again = (source: SourceView): ControlSource | null =>
	source.kind === 'snapshot'
		? null
		: source.kind === 'git'
			? { ...source, kind: 'commit' }
			: source;

export async function deploy(
	hosts: Hostname[],
	source: ControlSource,
	action: ControlAction,
	order = draw()
) {
	return tell({ kind: 'deploy', order, hosts, source, action });
}

export const rollback = (host: Hostname, number: number) =>
	deploy([host], { kind: 'generation', number }, 'switch');

/** the same job once more */
export const retry = (host: Hostname, job: JobCard) => {
	const source = again(job.source);
	if (!source) return Promise.reject(new Error('Only the machine it came from can send it again.'));
	return deploy([host], source, job.action);
};

/** stops whatever a deployment still has to do */
export async function cancelAll(rows: DeploymentRow[]): Promise<Said> {
	const open = rows.filter((r) => r.wave !== null && r.job && r.job.state.kind !== 'finished');
	if (!open.length) throw new Error('There is nothing left to cancel.');
	const said = await Promise.allSettled(open.map((r) => cancel(r.host, r.job!.id)));
	const ok = said.flatMap((s) => (s.status === 'fulfilled' ? [s.value] : []));
	const [bad] = said.flatMap((s) => (s.status === 'rejected' ? [s.reason as Error] : []));
	if (!ok.length) throw bad;
	if (bad) return { text: `Stopping ${ok.length} of ${said.length}. ${bad.message}`, partly: true };
	return ok.length === 1 ? ok[0] : { text: `stopping ${ok.length} jobs` };
}
