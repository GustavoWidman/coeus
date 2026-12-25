/** Short notes about what an order came to, gone by themselves. */
import type { State } from '#lib/derive/job.ts';

export interface Toast {
	id: number;
	state: State;
	text: string;
	leaving: boolean;
}

const STAYS = { done: 4000, failed: 8000 };
const LEAVES = 220;

let list = $state<Toast[]>([]);
let next = 0;

export function toast(state: 'done' | 'failed', text: string) {
	const id = next++;
	list.push({ id, state, text, leaving: false });
	setTimeout(() => dismiss(id), STAYS[state]);
}

export function dismiss(id: number) {
	const t = list.find((x) => x.id === id);
	if (!t || t.leaving) return;
	t.leaving = true;
	setTimeout(() => (list = list.filter((x) => x.id !== id)), LEAVES);
}

export const toasts = {
	get list() {
		return list;
	}
};
