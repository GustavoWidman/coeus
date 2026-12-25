<!-- One reading out of a whole. Its scale is real: a block for each core, or for each quarter. -->
<script lang="ts">
	import { scale } from './geometry.ts';

	let {
		name,
		share,
		value,
		of,
		blocks = 4
	}: { name: string; share: number; value: string; of: string; blocks?: number } = $props();

	const s = $derived(scale(share, blocks, 69));
</script>

<div class="gauge" role="img" aria-label="{name} {value} {of}">
	<svg viewBox="-70 -70 140 140">
		<path class="t-off" stroke-width={s.width} d={s.all} />
		<path class="t-done" stroke-width={s.width} d={s.lit} />
	</svg>
	<div>
		<span>{name}</span>
		<b>{value}</b>
		<span>{of}</span>
	</div>
</div>

<style>
	.gauge {
		position: relative;
		aspect-ratio: 1;
	}

	svg {
		display: block;
		width: 100%;
		height: 100%;
	}

	path {
		fill: none;
		stroke: currentColor;
	}

	div > div {
		position: absolute;
		inset: 0;
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		line-height: 1.2;
		white-space: nowrap;
	}

	b {
		font-size: 25px;
		font-weight: 600;
		letter-spacing: -0.025em;
		line-height: 1.12;
	}

	span {
		font-size: 13px;
		color: var(--mute);
	}
</style>
