/**
 * The stream's messages, checked against the types the server declares. Everything past here
 * trusts its types. A field the app does not know is dropped, so a newer server may add fields.
 */
import type {
	ActionView,
	CommitView,
	DeploymentRow,
	DeploymentView,
	FleetEvent,
	FollowView,
	FreezeView,
	Hostname,
	JobCard,
	JobStateView,
	LinkView,
	LiveProgress,
	MachineCard,
	MachineState,
	OrderId,
	OriginView,
	OutcomeView,
	PhaseSpan,
	PhaseView,
	SourceView,
	TallyView,
	UnreachView,
	Verdict,
	Viewer,
	VitalsView,
	WaveView
} from './types.ts';

export class ParseError extends Error {}

/** the version of the server's messages that this build reads */
export const SCHEMA = 2;

/** the server's messages are of another version, so none of them can be trusted to read right */
export class Outdated extends ParseError {}

export type Parser<T> = (value: unknown, at: string) => T;

const fail = (at: string, want: string): never => {
	throw new ParseError(`${at}: not ${want}`);
};

export const str: Parser<string> = (v, at) => (typeof v === 'string' ? v : fail(at, 'a string'));
export const num: Parser<number> = (v, at) =>
	typeof v === 'number' && Number.isFinite(v) ? v : fail(at, 'a number');
export const bool: Parser<boolean> = (v, at) =>
	typeof v === 'boolean' ? v : fail(at, 'true or false');
export const host = str as Parser<Hostname>;
const order = str as Parser<OrderId>;

export const nullable =
	<T>(p: Parser<T>): Parser<T | null> =>
	(v, at) =>
		v === null ? null : p(v, at);

/** a field the server leaves out when it says nothing, or because it is older than the field */
export const optional =
	<T>(p: Parser<T>, otherwise: T): Parser<T> =>
	(v, at) =>
		v === undefined ? otherwise : p(v, at);

export const list =
	<T>(p: Parser<T>): Parser<T[]> =>
	(v, at) =>
		Array.isArray(v) ? v.map((x, i) => p(x, `${at}[${i}]`)) : fail(at, 'a list');

export const oneOf =
	<T extends string>(...values: T[]): Parser<T> =>
	(v, at) =>
		values.includes(v as T) ? (v as T) : fail(at, values.join(' or '));

const record = (v: unknown, at: string) =>
	typeof v === 'object' && v !== null && !Array.isArray(v)
		? (v as Record<string, unknown>)
		: fail(at, 'an object');

export function obj<T>(shape: { [K in keyof T]-?: Parser<T[K]> }): Parser<T> {
	return (v, at) => {
		const r = record(v, at);
		const out = {} as T;
		for (const k in shape) out[k] = shape[k](r[k], `${at}.${k}`);
		return out;
	};
}

type Cases<T extends { kind: string }> = {
	[K in T['kind']]: Parser<Omit<Extract<T, { kind: K }>, 'kind'>>;
};

export function tagged<T extends { kind: string }>(cases: Cases<T>): Parser<T> {
	return (v, at) => {
		const kind = record(v, at).kind as T['kind'];
		if (typeof kind !== 'string' || !Object.hasOwn(cases, kind))
			fail(`${at}.kind`, Object.keys(cases).join(' or '));
		return { kind, ...cases[kind](v, at) } as unknown as T;
	};
}

export const none: Parser<Record<never, never>> = (v, at) => (record(v, at), {});

export const phase: Parser<PhaseView> = oneOf(
	'preparing',
	'fetching',
	'evaluating',
	'building',
	'activating',
	'verifying'
);

export const source = tagged<SourceView>({
	git: obj({ rev: str, git_ref: nullable(str) }),
	snapshot: obj({ label: str, nar_hash: str }),
	generation: obj({ number: num })
});

const origin = tagged<OriginView>({
	user: obj({ user: str, host: str }),
	follow: none,
	github: obj({
		repository: str,
		workflow: str,
		run_id: num,
		attempt: num,
		url: str
	})
});

const failure = obj({ phase, message: str });
const outcome = tagged<OutcomeView>({
	succeeded: none,
	up_to_date: none,
	cancelled: none,
	interrupted: none,
	superseded: obj({ by: num }),
	failed: failure,
	rolled_back: failure
});

const action: Parser<ActionView> = oneOf('switch', 'boot', 'test', 'build');

export const job = obj<JobCard>({
	id: num,
	order,
	source,
	action,
	origin,
	state: tagged<JobStateView>({
		queued: none,
		running: obj({ phase }),
		finished: obj({ outcome })
	}),
	ordered_at: num,
	started_at: nullable(num),
	finished_at: nullable(num),
	phase_started_at: nullable(num),
	toplevel: nullable(str),
	attempt: num,
	phases: list(obj<PhaseSpan>({ phase, started_at: num, ended_at: nullable(num) })),
	diff: nullable(obj({ changes: num, size_delta: num }))
});

const link = tagged<LinkView>({
	connected: none,
	connecting: none,
	unreachable: obj({
		since: num,
		reason: tagged<UnreachView>({
			offline: obj({ last_seen: nullable(num) }),
			refused: obj({ detail: str }),
			failed: obj({ detail: str })
		})
	})
});

const follow = obj<FollowView>({
	git_ref: str,
	latest: nullable(obj({ rev: str, committed_at: num })),
	paused: bool,
	behind: nullable(num)
});

const freeze = obj<FreezeView>({ by: origin, reason: nullable(str), since: num, until: num });

const state = obj<MachineState>({
	seen_at: num,
	platform: oneOf('nixos', 'darwin'),
	system: str,
	version: str,
	daemon: oneOf('serving', 'restarting'),
	generation: nullable(num),
	current: nullable(str),
	pending_boot: bool,
	reboot_required: bool,
	deployed: nullable(source),
	follow: nullable(follow),
	running: nullable(job),
	next: nullable(job),
	recent: list(job),
	last_deploy: nullable(job),
	frozen: optional(nullable(freeze), null)
});

const machine = obj<MachineCard>({ host, link, state: nullable(state) });

const tally = obj<TallyView>({ done: num, expected: num, running: num, failed: num });

const progress = obj<LiveProgress>({
	host,
	job: num,
	builds: tally,
	downloads: tally,
	downloaded_bytes: num,
	expected_bytes: num,
	active: list(str)
});

const wave = obj<WaveView>({
	name: nullable(str),
	hosts: list(host),
	started_at: num,
	settled_at: nullable(num)
});

const row = obj<DeploymentRow>({
	host,
	wave: nullable(num),
	verdict: oneOf<Verdict>(
		'waiting',
		'running',
		'done',
		'superseded',
		'failed',
		'rolled_back',
		'cancelled',
		'interrupted',
		'pending',
		'catching_up',
		'caught_up'
	),
	job: nullable(job)
});

export const deployment = obj<DeploymentView>({
	order,
	source,
	origin,
	action,
	commits: list(str),
	ordered_at: num,
	settled_at: nullable(num),
	waves: list(wave),
	rows: list(row)
});

export const commit = obj<CommitView>({ rev: str, subject: str, author: str, committed_at: num });

const vitals = obj<VitalsView>({
	host,
	at: num,
	cpu: num,
	cores: num,
	memory_used: num,
	memory_total: num,
	disk_used: num,
	disk_total: num,
	booted_at: num
});

const viewer = obj<Viewer>({ login: str, device: str, expires_at: num });

const schema: Parser<number> = (value, at) => {
	const version = num(value, at);
	if (version !== SCHEMA) throw new Outdated(`${at}: ${version}, not ${SCHEMA}`);
	return version;
};

const event = tagged<FleetEvent>({
	snapshot: obj({
		// read first, since whatever follows it may have changed
		schema,
		now: num,
		build: str,
		served_by: host,
		viewer,
		machines: list(machine),
		progress: list(progress),
		vitals: list(vitals),
		deployments: list(deployment),
		commits: list(commit)
	}),
	machine: obj({ machine }),
	progress: obj({ progress }),
	progress_cleared: obj({ host }),
	vitals: obj({ vitals }),
	commits: obj({ commits: list(commit) }),
	deployment: obj({ deployment }),
	deployment_removed: obj({ order }),
	expired: none
});

export function json(data: string): unknown {
	try {
		return JSON.parse(data);
	} catch {
		throw new ParseError('not JSON');
	}
}

/** a parser of one kind of answer */
export const reads =
	<T>(p: Parser<T>, name: string) =>
	(data: string): T =>
		p(json(data), name);

export const parseFleetEvent = reads(event, 'event');
