/**
 * What shows before the fleet first arrives: nothing at first, so a quick answer never flashes
 * a placeholder, then a dial that waits, which once shown stays long enough not to flicker.
 */
import { fleet } from '#lib/stream/fleet.svelte.ts';

const QUIET = 300;
const HOLD = 400;

let view = $state<'nothing' | 'waiting' | 'fleet'>('nothing');
let held = $state(false);

setTimeout(() => {
	if (view !== 'nothing') return;
	view = 'waiting';
	setTimeout(() => (held = true), HOLD);
}, QUIET);

$effect.root(() => {
	$effect(() => {
		if (fleet.ready && (view === 'nothing' || held)) view = 'fleet';
	});
});

export const boot = {
	get view() {
		return view;
	}
};
