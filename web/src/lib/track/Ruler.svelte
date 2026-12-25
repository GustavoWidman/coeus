<!-- The times along an axis. -->
<script lang="ts">
	import { clock } from '#lib/derive/format.ts';
	import type { Ms } from '#lib/wire/types.ts';
	import { along, marks, type Axis } from './axis.ts';

	let { axis, width, now }: { axis: Axis; width: number; now?: Ms | null } = $props();

	const times = $derived(marks(axis, Math.max(2, Math.floor(width / 84))));
	/** a mark that the time now would stand on gives way to it */
	const hides = (t: Ms) =>
		now != null && Math.abs(along(axis, now) - along(axis, axis.from + t)) * width < 4200;
</script>

<div class="ruler" aria-hidden="true">
	{#each times as t (t)}
		<span class:off={hides(t)} style:left="{along(axis, axis.from + t)}%">{clock(t)}</span>
	{/each}
</div>

<style>
	.ruler {
		position: relative;
		height: 22px;
		font-size: 13px;
		line-height: 18px;
		color: var(--mute);
	}

	span {
		position: absolute;
		white-space: nowrap;
	}

	.off {
		opacity: 0;
	}
</style>
