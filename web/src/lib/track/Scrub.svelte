<!--
	The part of a job's page that says where in its time the page stands, and takes it anywhere
	else: press, drag, or step with the arrows.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { clock } from '#lib/derive/format.ts';
	import type { Ms } from '#lib/wire/types.ts';
	import { along, type Axis } from './axis.ts';

	let {
		axis,
		at,
		seek,
		children
	}: {
		axis: Axis;
		/** where the page stands, or null before it reaches the log */
		at: Ms | null;
		/** `back` is a step to before where it stands */
		seek: (at: Ms, back?: boolean) => void;
		children: Snippet;
	} = $props();

	let dragged = $state<Ms | null>(null);
	const shown = $derived(dragged ?? at);

	const when = (e: PointerEvent) => {
		const box = (e.currentTarget as Element).getBoundingClientRect();
		const share = Math.min(1, Math.max(0, (e.clientX - box.left) / box.width));
		return axis.from + share * (axis.to - axis.from);
	};

	function down(e: PointerEvent) {
		if (e.button !== 0) return;
		(e.currentTarget as Element).setPointerCapture(e.pointerId);
		move(e, true);
	}

	function move(e: PointerEvent, first = false) {
		if (!first && dragged === null) return;
		dragged = when(e);
		seek(dragged);
	}

	function keys(e: KeyboardEvent) {
		const by = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1 }[e.key];
		if (!by) return;
		e.preventDefault();
		seek((shown ?? axis.from) + by * Math.max(1000, (axis.to - axis.from) / 60), by < 0);
	}
</script>

<div
	class="scrub"
	role="slider"
	tabindex="0"
	aria-label="time in the log"
	aria-valuemin={0}
	aria-valuemax={Math.round((axis.to - axis.from) / 1000)}
	aria-valuenow={Math.round(((shown ?? axis.from) - axis.from) / 1000)}
	aria-valuetext={clock((shown ?? axis.from) - axis.from)}
	onpointerdown={down}
	onpointermove={move}
	onpointerup={() => (dragged = null)}
	onpointercancel={() => (dragged = null)}
	onkeydown={keys}
>
	{@render children()}
	{#if shown !== null}<i style:left="{along(axis, shown)}%"></i>{/if}
</div>

<style>
	.scrub {
		position: relative;
		cursor: ew-resize;
		touch-action: none;
	}

	i {
		position: absolute;
		top: -4px;
		bottom: -4px;
		width: 4px;
		margin-left: -2px;
		border-radius: 2px;
		background: var(--ink);
		box-shadow: 0 0 0 1.5px var(--bg);
		pointer-events: none;
	}
</style>
