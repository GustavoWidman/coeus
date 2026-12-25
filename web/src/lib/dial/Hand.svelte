<!--
	Where a running job is: a longer tick over the ring, an element of its own so that turning it
	redraws nothing.
-->
<script lang="ts">
	import type { Ring } from './geometry.ts';

	let { hand, width }: { hand: NonNullable<Ring['hand']>; width: number } = $props();

	// the short way round, so a hand that passes noon does not sweep back
	let turned = 0;
	const angle = $derived.by(() => {
		const by = ((hand.angle - turned + 540) % 360) - 180;
		return (turned += by);
	});
</script>

<span
	class="hand t-{hand.tint}"
	style:transform="rotate({angle.toFixed(2)}deg)"
	style:--w="{((width / 402) * 100).toFixed(3)}%"
	aria-hidden="true"
>
	<i></i>
</span>

<style>
	/* a strip no wider than the tick, which stays inside of the dial however it is turned */
	.hand {
		position: absolute;
		inset: 0 auto 0 calc(50% - var(--w) / 2);
		width: var(--w);
		pointer-events: none;
		transition: transform 260ms var(--e);
	}

	i {
		position: absolute;
		top: 7.6%;
		width: 100%;
		height: 4.6%;
		background: currentColor;
		animation: beat 2s ease-in-out infinite;
	}

	/* unseen under a dialog, it would have the page styled again for each blink of a caret there */
	:global(html:has(dialog[open])) i {
		animation: none;
	}

	@keyframes beat {
		50% {
			opacity: 0.35;
		}
	}
</style>
