<!-- Stands where the fleet's dial will, until the fleet is there to draw. -->
<script lang="ts">
	import { age } from '#lib/stream/age.svelte.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';

	const says = $derived(
		fleet.link === 'down'
			? 'No machine answers. Asking again every 15 seconds.'
			: age.old
				? 'Still connecting.'
				: ''
	);
</script>

<main id="main" tabindex="-1" aria-busy="true">
	<svg viewBox="-100 -100 200 200" aria-hidden="true"><circle r="88" pathLength="120" /></svg>
	<p role="status">{says}</p>
</main>

<style>
	main {
		display: grid;
		justify-items: center;
		gap: 20px;
		padding: 18vh var(--pad) 0;
		animation: show var(--t3) var(--e);
	}

	svg {
		width: min(240px, 60vw);
		fill: none;
		stroke: var(--off);
		stroke-width: 9;
		stroke-dasharray: 0.34 0.66;
	}

	p {
		min-height: 1.45em;
		color: var(--mute);
		text-align: center;
	}

	@keyframes show {
		from {
			opacity: 0;
		}
	}
</style>
