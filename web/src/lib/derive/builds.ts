/** What nix built during a job, as a person looks for it. */
import type { BuildSpan, BuildStateView, Ms } from '#lib/wire/types.ts';

const RANK: Record<BuildStateView, number> = { failed: 0, running: 1, stopped: 2, built: 3 };

export const took = (b: BuildSpan, now: Ms) => (b.ended_at ?? now) - b.started_at;

/** what failed first, then what runs, then what took longest */
export const telling = (builds: readonly BuildSpan[], now: Ms) =>
	[...builds].sort((a, b) => RANK[a.state] - RANK[b.state] || took(b, now) - took(a, now));
