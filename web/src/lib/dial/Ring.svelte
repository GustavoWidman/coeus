<!-- What a ring draws, inside the drawing of a dial. The hand of a job that runs is `Hand`. -->
<script lang="ts">
	import { INNER, OUTER, type Ring } from './geometry.ts';

	let {
		ring,
		inner = INNER,
		outer = OUTER
	}: { ring: Ring; inner?: number; outer?: number } = $props();

	const length = $derived(outer - inner);
	const hand = $derived(ring.hand?.stopped ? ring.hand : null);
</script>

{#each ring.marks as mark (mark.tint)}
	<path class="tick t-{mark.tint}" stroke-width={ring.width} d={mark.d} />
{/each}
{#if ring.fresh}
	{#key ring.fresh.key}
		<path class="tick fresh t-{ring.fresh.tint}" stroke-width={ring.width} d={ring.fresh.d} />
	{/key}
{/if}
{#if hand}
	<g class="tick t-{hand.tint}" transform="rotate({hand.angle.toFixed(2)})">
		<path stroke-width={ring.width} d="M0 {-inner + length * 0.5}V{-outer - length * 0.16}" />
		{#if hand.wrong}
			<path
				class="x"
				d="M-4.5 -4.5l9 9m0 -9l-9 9"
				transform="translate(0 {-inner + length * 0.5 + 11}) rotate({(-hand.angle).toFixed(1)})"
			/>
		{/if}
	</g>
{/if}

<style>
	.tick {
		fill: none;
		stroke: currentColor;
	}

	.x {
		stroke-width: 2.6;
		stroke-linecap: square;
	}

	.fresh {
		animation: light var(--t3) var(--e);
	}

	@keyframes light {
		from {
			opacity: 0;
		}
	}
</style>
