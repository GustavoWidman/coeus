<!-- What nix built during a job, each against the job's own time. Picking one reads its log. -->
<script lang="ts">
	import { telling, took } from '#lib/derive/builds.ts';
	import { clock, plural } from '#lib/derive/format.ts';
	import type { BuildSpan, Ms } from '#lib/wire/types.ts';
	import { along, type Axis } from './axis.ts';

	let {
		axis,
		builds,
		now,
		picked,
		pick,
		first = 6
	}: {
		axis: Axis;
		builds: readonly BuildSpan[];
		now: Ms;
		picked: string | null;
		pick: (name: string | null) => void;
		first?: number;
	} = $props();

	let all = $state(false);
	const sorted = $derived(telling(builds, now));
	const shown = $derived.by(() => {
		if (all) return sorted;
		const some = sorted.slice(0, first);
		const on = picked !== null && !some.some((b) => b.name === picked);
		return on ? [...some, ...sorted.filter((b) => b.name === picked).slice(0, 1)] : some;
	});
</script>

<ul class:some={picked !== null}>
	{#each shown as b (b.line)}
		{@const from = along(axis, b.started_at)}
		<li>
			<button
				aria-pressed={picked === b.name}
				class:on={picked === b.name}
				onclick={() => pick(picked === b.name ? null : b.name)}
			>
				<span class="name mono">{b.name}</span>
				<span class="lane">
					<i
						class={b.state}
						style:left="{from}%"
						style:width="max({along(axis, b.ended_at ?? now) - from}%, 3px)"
					></i>
				</span>
				<span class="took" class:bad={b.state === 'failed'} class:run={b.state === 'running'}>
					{b.state === 'failed' || b.state === 'stopped' ? `${b.state} ` : ''}{clock(took(b, now))}
				</span>
			</button>
		</li>
	{/each}
</ul>
{#if sorted.length > first}
	<button class="more in" onclick={() => (all = !all)}>
		{all ? 'show fewer' : `show all ${plural(sorted.length, 'build')}`}
	</button>
{/if}

<style>
	button {
		display: grid;
		align-items: center;
		width: 100%;
	}

	li > button {
		grid-template-columns: var(--name) minmax(0, 1fr) var(--tail);
		gap: 20px;
		min-height: 28px;
		border-radius: var(--r1);
	}

	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.lane {
		position: relative;
		height: 10px;
	}

	i {
		position: absolute;
		inset: 0 auto;
		border-radius: 2px;
		background: var(--past);
	}

	.running {
		background: var(--acc);
	}

	.failed {
		background: var(--bad);
	}

	.stopped {
		background: var(--off);
	}

	.took {
		text-align: right;
		white-space: nowrap;
		color: var(--mute);
	}

	.some button:not(.on) {
		opacity: 0.45;
	}

	.on .name {
		font-weight: 600;
	}

	.more {
		width: auto;
		padding: 8px 0;
		color: var(--mute);
	}

	@media (hover: hover) {
		li > button:hover {
			opacity: 1 !important;
			background: var(--press);
		}
	}

	@media (max-width: 820px) {
		li > button {
			grid-template-columns: minmax(0, 1fr) auto;
			gap: 6px 12px;
			padding: 9px 0;
		}

		.lane {
			grid-area: 2 / 1 / auto / 3;
			height: 6px;
		}
	}
</style>
