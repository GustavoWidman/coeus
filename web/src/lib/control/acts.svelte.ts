/**
 * Orders on their way out, by what they do. A button shows its order's state wherever the
 * order is offered, and still does when a screen is left and opened again.
 */
import { toast } from '#lib/shell/toasts.svelte.ts';

export type Stage = 'idle' | 'pending' | 'done' | 'failed';

const stages = $state<Record<string, Stage>>({});

/** how long an answer stands on the button that asked */
const STANDS = 3000;

export const stage = (act: string): Stage => stages[act] ?? 'idle';

/** sends an order once: `run` answers with what came of it, or throws why nothing did */
export async function perform(act: string, run: () => Promise<string>) {
	if (stage(act) !== 'idle') return;
	stages[act] = 'pending';
	try {
		toast('done', await run());
		stages[act] = 'done';
	} catch (error) {
		toast('failed', error instanceof Error ? error.message : String(error));
		stages[act] = 'failed';
	}
	setTimeout(() => delete stages[act], STANDS);
}
