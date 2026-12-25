<!-- What one job did along an axis: a stretch for each phase, named where the name fits. -->
<script lang="ts">
	import { clock } from '#lib/derive/format.ts';
	import { along, type Axis, type Segment } from './axis.ts';

	let {
		axis,
		segments,
		width,
		thin = false
	}: {
		axis: Axis;
		segments: Segment[];
		/** of the whole axis, in px */
		width: number;
		/** too low for names */
		thin?: boolean;
	} = $props();

	const LETTER = 7.2;
	const PAD = 18;

	const drawn = $derived(
		segments.map((s) => {
			const left = along(axis, s.from);
			const wide = along(axis, s.to) - left;
			const room = (wide / 100) * width - PAD;
			const name = s.phase ?? '';
			const took = clock(s.to - s.from);
			const fits = !thin && s.tone !== 'ahead' && room > name.length * LETTER;
			return {
				...s,
				left,
				wide,
				name: fits ? name : '',
				took: fits && room > (name.length + took.length + 1) * LETTER ? took : ''
			};
		})
	);
</script>

<div class="bar" class:thin>
	{#each drawn as s, i (i)}
		<span
			class={s.tone}
			style:left="{s.left}%"
			style:width="max({s.wide}% - 1px, 2px)"
			title={s.phase ? `${s.phase} ${clock(s.to - s.from)}` : null}
		>
			{#if s.name}<b>{s.name}</b>{/if}
			{#if s.took}<i>{s.took}</i>{/if}
		</span>
	{/each}
</div>

<style>
	.bar {
		position: relative;
		height: 26px;
	}

	.thin {
		height: 10px;
	}

	span {
		position: absolute;
		top: 0;
		bottom: 0;
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		padding: 0 9px;
		overflow: hidden;
		border-radius: 3px;
		font-size: 13px;
		white-space: nowrap;
	}

	.thin span {
		padding: 0;
		border-radius: 2px;
	}

	b {
		font-weight: 500;
	}

	i {
		font-style: normal;
	}

	.past {
		background: var(--past);
		color: var(--on-past);
	}

	.change {
		background: var(--ink);
		color: var(--on-ink);
	}

	.run {
		background: var(--acc);
		color: var(--on-tint);
	}

	.bad {
		background: var(--bad);
		color: var(--on-tint);
	}

	.warn {
		background: var(--warn);
		color: #141413;
	}

	.cut {
		background: var(--bg2);
		color: var(--mute);
		box-shadow: inset 0 0 0 1px var(--mute);
	}

	.ahead {
		box-shadow: inset 0 0 0 1px var(--rule2);
	}
</style>
