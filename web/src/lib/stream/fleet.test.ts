import { describe, expect, test } from 'vitest';
import {
	card,
	commit,
	deployment,
	finished,
	host,
	job,
	progress,
	T,
	vitals
} from '#lib/test/cards.ts';
import type { FleetEvent, Hostname, OrderId } from '#lib/wire/types.ts';
import { Fleet } from './fleet.svelte.ts';

const snapshot = (over: Partial<Extract<FleetEvent, { kind: 'snapshot' }>> = {}): FleetEvent => ({
	kind: 'snapshot',
	schema: 2,
	now: T,
	build: '',
	served_by: host('lab'),
	viewer: { login: 'gustavo@github', device: 'iphone', expires_at: T },
	machines: [card('altar'), card('lab', { running: job() })],
	progress: [progress()],
	vitals: [vitals('lab')],
	deployments: [deployment()],
	commits: [commit('2cbe6da', 'lab: move the llm router')],
	...over
});

describe('Fleet', () => {
	test('is ready once a snapshot arrives', () => {
		const f = new Fleet();
		expect(f.ready).toBe(false);
		f.apply([snapshot()]);
		expect(f.ready).toBe(true);
		expect(f.machines.map((m) => m.host)).toEqual(['altar', 'lab']);
	});

	test('replaces a machine in place and leaves the others as they are', () => {
		const f = new Fleet();
		f.apply([snapshot()]);
		const altar = f.machine('altar');
		const lab = card('lab', { recent: [finished(61, { kind: 'succeeded' }, T)] });
		f.apply([{ kind: 'machine', machine: lab }]);
		expect(f.machines.map((m) => m.host)).toEqual(['altar', 'lab']);
		expect(f.machine('altar')).toBe(altar);
		expect(f.machine('lab')).toBe(lab);
	});

	test('keeps the last vitals of each machine and the commits it is told', () => {
		const f = new Fleet();
		f.apply([snapshot(), { kind: 'vitals', vitals: vitals('altar', { cpu: 0.9 }) }]);
		expect(f.vitals[host('lab')]?.cpu).toBe(0.46);
		expect(f.vitals[host('altar')]?.cpu).toBe(0.9);
		f.apply([{ kind: 'commits', commits: [commit('91f0e2a', 'zfs: pin 2.2.7')] }]);
		expect([...f.commits.keys()]).toEqual(['91f0e2a']);
		const known = f.commits;
		f.learn([commit('91f0e2a', 'zfs: pin 2.2.7')]);
		expect(f.commits).toBe(known);
		f.learn([commit('c41aa90', 'flake: update inputs')]);
		expect(f.commits.get('91f0e2a')?.subject).toBe('zfs: pin 2.2.7');
		expect(f.commits.get('c41aa90')?.subject).toBe('flake: update inputs');
	});

	test('clears progress, and keeps deployments newest first', () => {
		const f = new Fleet();
		f.apply([snapshot()]);
		f.apply([
			{ kind: 'progress_cleared', host: 'lab' as Hostname },
			{ kind: 'deployment', deployment: deployment({ order: 'new' as OrderId, ordered_at: T }) },
			{
				kind: 'deployment',
				deployment: deployment({ order: 'old' as OrderId, ordered_at: T - 1e9 })
			}
		]);
		expect(f.progress[host('lab')]).toBeUndefined();
		expect(f.deployments.map((d) => d.order)).toEqual(['new', '2d2eef4459f7ebbf', 'old']);
		f.apply([{ kind: 'deployment_removed', order: 'new' as OrderId }]);
		expect(f.deployments.map((d) => d.order)).toEqual(['2d2eef4459f7ebbf', 'old']);
	});
});

describe('Fleet while hosts are down', () => {
	test('shows a kept snapshot until the stream sends its own', () => {
		const f = new Fleet();
		const kept = snapshot({ served_by: host('oracle-1') }) as Extract<
			FleetEvent,
			{ kind: 'snapshot' }
		>;
		f.restore(kept, T - 60_000);
		expect(f.ready).toBe(true);
		expect(f.cached).toBe(true);
		expect(f.asOf).toBe(T - 60_000);
		expect(f.snapshot()?.served_by).toBe('oracle-1');
		f.setLink('live');
		f.apply([snapshot()]);
		expect(f.cached).toBe(false);
		expect(f.asOf).toBeNull();
		expect(f.servedBy).toBe('lab');
	});

	test('a kept snapshot never replaces what the stream sent', () => {
		const f = new Fleet();
		f.apply([snapshot()]);
		f.restore(
			snapshot({ served_by: host('oracle-1') }) as Extract<FleetEvent, { kind: 'snapshot' }>,
			T
		);
		expect(f.servedBy).toBe('lab');
		expect(f.cached).toBe(false);
	});

	test('marks when the screen stopped being news, and which status said so', () => {
		const f = new Fleet();
		f.setLink('live');
		f.setLink('down', 503);
		expect(f.down).toBe(503);
		expect(f.asOf).not.toBeNull();
		f.setLink('live');
		expect(f.down).toBeNull();
		expect(f.asOf).toBeNull();
	});
});
