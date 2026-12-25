/**
 * Whether what is on screen may be old. A stream that breaks and is back within a few seconds,
 * as every return to the app is, says nothing.
 */
import { moment } from '#lib/derive/format.ts';
import { fleet } from './fleet.svelte.ts';

const PATIENCE = 5_000;

let old = $state(false);
/** the stream closes while nobody looks, which makes nothing old */
let hidden = $state(document.hidden);
document.addEventListener('visibilitychange', () => (hidden = document.hidden));

$effect.root(() => {
	$effect(() => {
		if (fleet.link === 'live' || hidden) return void (old = false);
		const timer = setTimeout(() => (old = true), PATIENCE);
		return () => clearTimeout(timer);
	});
});

export const age = {
	get old() {
		return old;
	},
	/** when it was true, and what is being done about it */
	get text() {
		const seen = fleet.asOf === null ? '' : `As of ${moment(fleet.asOf, Date.now())}. `;
		return fleet.link === 'down'
			? `${seen}No machine answers, asking again every 15 seconds.`
			: `${seen}Reconnecting.`;
	}
};
