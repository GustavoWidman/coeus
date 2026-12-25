/**
 * Orders on their way out, by what they do. A button shows its order's state wherever the
 * order is offered, and still does when a screen is left and opened again.
 */
import { toast } from '#lib/shell/toasts.svelte.ts';

export type Stage = 'idle' | 'pending' | 'done' | 'failed';

const stages = $state<Record<string, Stage>>({});
/** why the last try of an order came to nothing, for the place that asked to tell it itself */
const reasons = $state<Record<string, string>>({});

/** how long an answer stands on the button that asked */
const STANDS = 3000;

export const stage = (act: string): Stage => stages[act] ?? 'idle';
export const reason = (act: string): string => reasons[act] ?? '';

/**
 * Sends an order once: `run` answers with what came of it, or throws why nothing did. Over a
 * dialog a toast would lie under it, so what goes wrong there is told `here`, beside the button.
 */
export async function perform(act: string, run: () => Promise<string>, here = false) {
	if (stage(act) !== 'idle') return;
	stages[act] = 'pending';
	delete reasons[act];
	try {
		toast('done', await run());
		stages[act] = 'done';
	} catch (error) {
		const why = error instanceof Error ? error.message : String(error);
		if (here) reasons[act] = why;
		else toast('failed', why);
		stages[act] = 'failed';
	}
	setTimeout(() => delete stages[act], STANDS);
}
