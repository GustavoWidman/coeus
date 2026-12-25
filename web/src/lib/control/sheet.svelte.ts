/** The deploy sheet, opened from any screen with whatever that screen is about filled in. */
import type { ControlAction, ControlSource, Hostname } from '#lib/wire/types.ts';

export interface Wanted {
	hosts?: Hostname[];
	source?: ControlSource;
	action?: ControlAction;
}

let wanted = $state.raw<Wanted | null>(null);

export const sheet = {
	get wanted() {
		return wanted;
	},
	open: (w: Wanted = {}) => (wanted = w),
	close: () => (wanted = null)
};
