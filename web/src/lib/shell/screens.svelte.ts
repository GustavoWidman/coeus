/** The screens' code. The fleet's comes with the app, the others as they are first opened. */
import type { Component } from 'svelte';
import { loads } from '#lib/nav/router.svelte.ts';
import type { Screen } from '#lib/nav/routes.ts';
import Fleet from '#lib/screens/Fleet.svelte';

const code: Partial<Record<Screen, () => Promise<{ default: Component }>>> = {
	deployments: () => import('#lib/screens/Deployments.svelte'),
	deployment: () => import('#lib/screens/Deployment.svelte'),
	machine: () => import('#lib/screens/Machine.svelte'),
	job: () => import('#lib/screens/Job.svelte'),
	settings: () => import('#lib/screens/Settings.svelte')
};

let here = $state.raw<Partial<Record<Screen, Component>>>({ fleet: Fleet });

export const drawn = (screen: Screen) => here[screen];

export async function load(screen: Screen) {
	if (here[screen]) return;
	const loaded = await code[screen]?.();
	if (loaded) here = { ...here, [screen]: loaded.default };
}

export const palette = () => import('./Palette.svelte');
export const deploy = () => import('#lib/control/Deploy.svelte');

/** brings in the rest once the screen opened is up, so nothing is waited for later */
export function preload() {
	const all = () => {
		for (const screen of Object.keys(code) as Screen[]) load(screen).catch(() => {});
		for (const more of [palette, deploy]) more().catch(() => {});
	};
	if ('requestIdleCallback' in window) requestIdleCallback(all, { timeout: 3000 });
	else setTimeout(all, 1500);
}

loads((screen) => (here[screen] ? undefined : load(screen).catch(() => {})));
