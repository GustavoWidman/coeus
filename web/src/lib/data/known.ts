/** A job as the stream already tells of it, which is there before its own report is. */
import { fleet } from '#lib/stream/fleet.svelte.ts';
import type { JobCard } from '#lib/wire/types.ts';

export function known(host: string, id: number): JobCard | null {
	const s = fleet.machine(host)?.state;
	const near = s ? [s.running, s.next, s.last_deploy, ...s.recent] : [];
	const found = near.find((job) => job?.id === id);
	if (found) return found;
	for (const d of fleet.deployments)
		for (const row of d.rows) if (row.host === host && row.job?.id === id) return row.job;
	return null;
}
