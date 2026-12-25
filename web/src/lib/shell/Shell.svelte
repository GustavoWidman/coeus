<!-- The app past signing in: where to go, the screen that is open, and what lies over it. -->
<script lang="ts">
	import '#lib/stream/run.ts';
	import { ask, orders } from '#lib/control/orders.svelte.ts';
	import { sheet } from '#lib/control/sheet.svelte.ts';
	import { nav } from '#lib/nav/router.svelte.ts';
	import { about } from '#lib/nav/routes.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { width } from '#lib/ui/width.svelte.ts';
	import { boot } from './boot.svelte.ts';
	import Boot from './Boot.svelte';
	import './moves.css';
	import { deploy, drawn, load, palette, preload } from './screens.svelte.ts';
	import Sidebar from './Sidebar.svelte';
	import Tabs from './Tabs.svelte';
	import Toasts from './Toasts.svelte';

	const Screen = $derived(drawn(nav.route.screen));

	let finding = $state(false);
	const find = () => (finding = true);

	function keys(e: KeyboardEvent) {
		if (e.key.toLowerCase() !== 'k' || !(e.metaKey || e.ctrlKey) || e.altKey) return;
		e.preventDefault();
		finding = !finding;
	}

	void load(nav.route.screen).then(preload);
	void ask();
	// a server that did not say whether it takes orders is asked again once it is back
	$effect(() => {
		if (fleet.link === 'live' && !orders.known) void ask();
	});
</script>

<svelte:window onkeydown={keys} />

<button class="skip" onclick={() => document.getElementById('main')?.focus()}>
	go to the content
</button>
{#if !width.phone}<Sidebar {find} />{/if}
<div class="page">
	{#if boot.view === 'waiting'}
		<Boot />
	{:else if boot.view === 'fleet' && Screen}
		<!-- a screen about something else starts over -->
		{#key about(nav.route)}<Screen />{/key}
	{/if}
</div>
{#if width.phone && nav.route.screen !== 'job'}<Tabs />{/if}
<Toasts />
{#if sheet.wanted}
	{#key sheet.wanted}
		{#await deploy() then m}<m.default wanted={sheet.wanted} />{/await}
	{/key}
{/if}
{#if finding}
	{#await palette() then m}<m.default close={() => (finding = false)} />{/await}
{/if}

<style>
	.skip {
		position: fixed;
		z-index: 9;
		top: 8px;
		left: 8px;
		padding: 8px 14px;
		border-radius: var(--r1);
		background: var(--ink);
		color: var(--on-ink);
	}

	.skip:not(:focus-visible) {
		opacity: 0;
		pointer-events: none;
	}

	@media (min-width: 821px) {
		.page {
			padding-left: 248px;
		}
	}
</style>
