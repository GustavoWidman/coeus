<!-- The three places a thumb goes, at the bottom of a phone. -->
<script lang="ts">
	import { status } from '#lib/derive/machine.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { nav } from '#lib/nav/router.svelte.ts';
	import { tab } from '#lib/nav/routes.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';

	const at = $derived(tab(nav.route));
	/** the fleet's mark is the state a person would want to know of from anywhere */
	const most = $derived.by(() => {
		const all = fleet.machines.map((m) => status(m, fleet.progress[m.host], now.ms));
		return (
			all.find((s) => s.state === 'running') ??
			all.find((s) => s.state === 'failed' || s.state === 'rolled back') ?? {
				state: 'done' as const,
				share: 0
			}
		);
	});
	const current = (name: string) => (name === at ? 'page' : undefined);
</script>

<nav class="tabs" aria-label="coeus">
	<a href="/" aria-current={current('fleet')}>
		<Glyph state={most.state} share={most.share} size={23} /><span>fleet</span>
	</a>
	<a href="/deployments" aria-current={current('deployments')}>
		<Icon name="lanes" size={24} /><span>deployments</span>
	</a>
	<a href="/settings" aria-current={current('settings')}>
		<Icon name="knob" size={24} /><span>settings</span>
	</a>
</nav>

<style>
	.tabs {
		position: fixed;
		z-index: 5;
		inset: auto 0 0;
		display: grid;
		grid-template-columns: repeat(3, 1fr);
		height: var(--tabs);
		background: var(--bg);
		border-top: 1px solid var(--rule);
		view-transition-name: tabs;
	}

	a {
		display: grid;
		justify-items: center;
		align-content: center;
		gap: 2px;
		height: 51px;
		font-size: 13px;
		font-weight: 500;
		line-height: 1.2;
		color: var(--mute);
	}

	a[aria-current] {
		color: var(--ink);
	}

	a:active {
		opacity: 0.5;
	}
</style>
