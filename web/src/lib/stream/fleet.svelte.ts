/**
 * The fleet as the stream last described it. Every entity arrives whole and replaces the one
 * before it, so each lives in a raw value that changes identity only when the entity does.
 */
import type { Card } from '#lib/derive/machine.ts';
import type {
	CommitView,
	DeploymentView,
	FleetEvent,
	Hostname,
	LiveProgress,
	MachineCard,
	Ms,
	Viewer,
	VitalsView
} from '#lib/wire/types.ts';

/**
 * how the stream stands: not answered yet, open, waiting to try again after it failed or ended,
 * or waiting because no host serves the site at all
 */
export type Link = 'connecting' | 'live' | 'retrying' | 'down';

export class Fleet {
	machines = $state.raw<Card[]>([]);
	progress = $state.raw<Partial<Record<Hostname, LiveProgress>>>({});
	vitals = $state.raw<Partial<Record<Hostname, VitalsView>>>({});
	deployments = $state.raw<DeploymentView[]>([]);
	/** every commit the fleet's revisions name, by revision, newest first */
	commits = $state.raw<ReadonlyMap<string, CommitView>>(new Map());
	servedBy = $state.raw<Hostname | null>(null);
	schema = 0;
	/** the server's time when it sent the last snapshot */
	now: Ms = 0;
	build = '';
	viewer = $state.raw<Viewer | null>(null);
	link = $state<Link>('connecting');
	/** the status that said every host is down, while one did */
	down = $state<number | null>(null);
	/** when what is on screen was last known to be true, once it may no longer be */
	asOf = $state<Ms | null>(null);
	/** what is on screen came from this device's cache, and the stream has not replaced it */
	cached = $state(false);

	get ready() {
		return this.servedBy !== null;
	}

	/** the stream's state; leaving `live` marks the moment what is on screen stopped being news */
	setLink(link: Link, status?: number) {
		if (this.link === 'live' && link !== 'live') this.asOf = Date.now();
		if (link === 'live') this.asOf = null;
		this.down = link === 'down' ? (status ?? 530) : null;
		this.link = link;
	}

	/** shows a snapshot this device kept from `savedAt`, unless the stream has sent its own */
	restore(snapshot: Extract<FleetEvent, { kind: 'snapshot' }>, savedAt: Ms): boolean {
		if (this.ready) return false;
		this.one(snapshot);
		this.cached = true;
		if (this.link !== 'live') this.asOf = savedAt;
		return true;
	}

	/** the fleet as a snapshot, to keep for the next launch */
	snapshot(): Extract<FleetEvent, { kind: 'snapshot' }> | null {
		if (!this.servedBy || !this.viewer) return null;
		return {
			kind: 'snapshot',
			schema: this.schema,
			now: this.now,
			build: this.build,
			served_by: this.servedBy,
			viewer: this.viewer,
			machines: this.machines,
			progress: Object.values(this.progress) as LiveProgress[],
			vitals: Object.values(this.vitals) as VitalsView[],
			deployments: this.deployments,
			commits: [...this.commits.values()]
		};
	}

	machine(host: string) {
		return this.machines.find((m) => m.host === host);
	}

	/** a machine and what its job last told, as the derivations ask for them */
	look = (host: string) => ({
		card: this.machine(host),
		progress: this.progress[host as Hostname]
	});

	/** this device had a machine reboot, which it is said to do until it is back */
	rebooting(host: Hostname, at: Ms) {
		this.machines = this.machines.map((m) => (m.host === host ? { ...m, rebooting: at } : m));
	}

	private read(next: MachineCard): Card {
		const { link, rebooting } = this.machine(next.host) ?? {};
		const back = link?.kind !== 'connected' && next.link.kind === 'connected';
		return rebooting && !back ? { ...next, rebooting } : next;
	}

	apply(events: FleetEvent[]) {
		for (const e of events) this.one(e);
	}

	/** learns commits that came with something older than the stream tells of */
	learn(commits: CommitView[]) {
		if (commits.every((c) => this.commits.has(c.rev))) return;
		this.commits = new Map([...this.commits, ...commits.map((c) => [c.rev, c] as const)]);
	}

	private one(e: FleetEvent) {
		switch (e.kind) {
			case 'snapshot':
				this.cached = false;
				this.now = e.now;
				this.schema = e.schema;
				this.build = e.build;
				this.machines = e.machines.map((m) => this.read(m));
				this.progress = Object.fromEntries(e.progress.map((p) => [p.host, p]));
				this.vitals = Object.fromEntries(e.vitals.map((v) => [v.host, v]));
				this.deployments = e.deployments;
				this.commits = new Map(e.commits.map((c) => [c.rev, c]));
				this.servedBy = e.served_by;
				this.viewer = e.viewer;
				return;
			case 'machine': {
				const next = this.read(e.machine);
				const i = this.machines.findIndex((m) => m.host === next.host);
				this.machines = i < 0 ? [...this.machines, next] : this.machines.with(i, next);
				return;
			}
			case 'progress':
				this.progress = { ...this.progress, [e.progress.host]: e.progress };
				return;
			case 'progress_cleared': {
				const { [e.host]: _, ...rest } = this.progress;
				this.progress = rest;
				return;
			}
			case 'vitals':
				this.vitals = { ...this.vitals, [e.vitals.host]: e.vitals };
				return;
			case 'commits':
				this.commits = new Map(e.commits.map((c) => [c.rev, c]));
				return;
			case 'deployment': {
				const d = e.deployment;
				this.deployments = [...this.deployments.filter((x) => x.order !== d.order), d].sort(
					(a, b) => b.ordered_at - a.ordered_at
				);
				return;
			}
			case 'deployment_removed':
				this.deployments = this.deployments.filter((d) => d.order !== e.order);
				return;
			case 'expired':
				return;
		}
	}
}

export const fleet = new Fleet();
