/** What was deployed and who asked for it, in words. */
import type { ActionView, CommitView, OriginView, SourceView } from '#lib/wire/types.ts';
import { short } from './format.ts';

export type Commits = ReadonlyMap<string, CommitView>;

/** what a source is called: its commit's subject where that is known */
export function title(source: SourceView, commits: Commits): string {
	switch (source.kind) {
		case 'git':
			return commits.get(source.rev)?.subject ?? `${source.git_ref ?? 'commit'} ${short(source.rev)}`;
		case 'snapshot':
			return `${source.label.split(/[:/]/).at(-1)} (working tree)`;
		case 'generation':
			return `generation ${source.number}`;
	}
}

/** the commit a source names, short, for the places that set it in mono */
export const rev = (source: SourceView | null | undefined) =>
	source?.kind === 'git' ? short(source.rev) : null;

export function origin(o: OriginView): string {
	switch (o.kind) {
		case 'github':
			return `github ${o.workflow} ${o.run_id}`;
		case 'user':
			return `${o.user} on ${o.host}`;
		case 'follow':
			return 'caught up by itself';
	}
}

/** whether an action changes the machine; a build is only a preview */
export const changes = (action: ActionView) => action !== 'build';

/** what an order is, by its action */
export function kind(action: ActionView, source: SourceView): string {
	if (source.kind === 'generation') return 'rollback';
	switch (action) {
		case 'switch':
			return 'deploy';
		case 'boot':
			return 'deploy at next boot';
		case 'test':
			return 'test';
		case 'build':
			return 'preview';
	}
}
