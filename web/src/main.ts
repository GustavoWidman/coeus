import { mount } from 'svelte';
import '#lib/ui/fonts.css';
import '#lib/ui/base.css';
import '#lib/ui/controls.css';
import '#lib/auth/device.ts';
import { go } from '#lib/nav/router.svelte.ts';
import { parse } from '#lib/nav/routes.ts';
import { missing, watch } from '#lib/update.ts';
import App from './App.svelte';

// the first files are asked for as the app mounts, so what catches a missing one comes before
addEventListener('vite:preloadError', missing);
mount(App, { target: document.getElementById('app')! });

// a tap on a notification while the app is open takes it to the screen the notification names
navigator.serviceWorker?.addEventListener('message', (event) => {
	const data = event.data as { kind?: unknown; path?: unknown } | null;
	const route = data?.kind === 'navigate' && typeof data.path === 'string' && parse(data.path);
	if (route) go(route);
});

if (import.meta.env.PROD) addEventListener('load', () => void watch());
