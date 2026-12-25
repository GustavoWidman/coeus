<!-- A reading out of a whole beside its number, in a row of a table. -->
<script lang="ts">
	let { share }: { share: number } = $props();

	const R = 6;
	const ROUND = 2 * Math.PI * R;
	const lit = $derived((Math.min(1, Math.max(0, share)) * ROUND).toFixed(1));
</script>

<svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
	<circle class="off" cx="8" cy="8" r={R} />
	<circle cx="8" cy="8" r={R} stroke-dasharray="{lit} {ROUND}" transform="rotate(-90 8 8)" />
</svg>

<style>
	svg {
		flex: none;
		fill: none;
		stroke: var(--ink2);
		stroke-width: 2.4;
	}

	.off {
		stroke: var(--off);
	}
</style>
