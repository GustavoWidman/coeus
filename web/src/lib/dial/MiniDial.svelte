<!-- One job as a solid ring with a figure in it, for the sizes where ticks would blur. -->
<script lang="ts">
	import type { Segment } from '#lib/track/axis.ts';
	import { arc } from './geometry.ts';

	let {
		segments,
		text,
		size = 92
	}: { segments: Segment[]; text: string; size?: number } = $props();

	const R = 43;
	const GAP = 3.5;

	const arcs = $derived.by(() => {
		if (!segments.length) return [];
		const from = segments[0].from;
		const all = Math.max(1, segments[segments.length - 1].to - from);
		return segments.flatMap((s) => {
			const a = ((s.from - from) / all) * 360;
			const b = ((s.to - from) / all) * 360;
			// a phase shorter than the gap after it is not drawn
			return b - a > GAP + 0.5 ? [{ tone: s.tone, d: arc(R, a, b - GAP) }] : [];
		});
	});
</script>

<span class="mini" style:width="{size}px" style:height="{size}px">
	<svg viewBox="-50 -50 100 100" aria-hidden="true">
		{#if arcs.length}
			{#each arcs as a, i (i)}<path class={a.tone} d={a.d} />{/each}
		{:else}
			<circle class="none" r={R} />
		{/if}
	</svg>
	<b>{text}</b>
</span>

<style>
	.mini {
		position: relative;
		display: grid;
		place-items: center;
		flex: none;
	}

	svg {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		fill: none;
		stroke: currentColor;
		stroke-width: 9;
	}

	b {
		font-size: 18px;
		font-weight: 600;
		letter-spacing: -0.02em;
	}

	.past {
		color: var(--past);
	}

	.change {
		color: var(--ink);
	}

	.run {
		color: var(--acc);
	}

	.bad {
		color: var(--bad);
	}

	.warn {
		color: var(--warn);
	}

	.cut {
		color: var(--mute);
	}

	.ahead,
	.none {
		color: var(--off);
	}

	.none {
		stroke-width: 6;
		stroke-dasharray: 1.5 7.5;
	}
</style>
