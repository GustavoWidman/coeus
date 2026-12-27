<!--
	A deployment against time: a lane for every machine, the waves they went in, and where it is
	now. The lane of a machine that catches up later says so instead.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { ago, clock } from '#lib/derive/format.ts';
	import { read, stateOf, TYPICAL, usual } from '#lib/derive/job.ts';
	import { freeze, past, unheard } from '#lib/derive/machine.ts';
	import { verdict, worked, type Standing } from '#lib/derive/deployment.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { href } from '#lib/nav/routes.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import type { DeploymentRow, DeploymentView, Ms } from '#lib/wire/types.ts';
	import { along, reach, segments, type Axis } from './axis.ts';
	import Bar from './Bar.svelte';
	import Ruler from './Ruler.svelte';

	let {
		d,
		standing,
		now,
		tail,
		tailed = '96px',
		head,
		under
	}: {
		d: DeploymentView;
		standing: Standing;
		now: Ms;
		/** what stands at the end of a lane, and how wide its column is */
		tail: Snippet<[DeploymentRow]>;
		tailed?: string;
		/** the names of the columns at the end */
		head?: Snippet;
		/** what stands under a machine's name */
		under?: Snippet<[DeploymentRow]>;
	} = $props();

	const LATER = {
		asleep: 'asleep, catches up when it wakes',
		frozen: 'frozen, catches up when it thaws',
		waiting: 'catches up by itself'
	};

	let width = $state(600);

	const stretch = reach();
	const axis: Axis = $derived.by(() => {
		const from = standing.started;
		const left = standing.live ? (standing.slowest?.left ?? 30_000) : 0;
		return { from, to: from + stretch(standing.elapsed + left, standing.live) };
	});

	const lanes = $derived(
		d.rows.map((row) => {
			const { job } = row;
			const inside = worked(job) && job.started_at < axis.to && row.wave !== null;
			const card = fleet.machine(row.host);
			const usually = card?.state ? usual(past(card.state)) : TYPICAL;
			const since = unheard(card, job);
			const reading = job && !since ? read(job, fleet.progress[row.host], usually, now) : null;
			const is = since && inside ? 'unreachable' : verdict(row);
			return {
				row,
				mark: inside || is === 'done' ? is : off(row),
				share: reading?.within ?? 0,
				bars: job && inside ? segments(job, reading, usually, since ?? now) : [],
				says: inside ? '' : why(row)
			};
		})
	);

	/** what keeps a machine from its commit, if anything does */
	function off(row: DeploymentRow) {
		const card = fleet.machine(row.host);
		if (card?.link.kind === 'unreachable') return 'asleep';
		return freeze(card?.state, now) ? 'frozen' : 'waiting';
	}
	/** a lane with nothing on it says why */
	function why(row: DeploymentRow): string {
		const { job, wave } = row;
		if (row.verdict === 'superseded') return 'a newer order replaced it';
		if (job && stateOf(job) === 'running') return 'catching up';
		if (job?.finished_at) return `caught up ${ago(job.finished_at, now)}`;
		if (wave !== null) return 'waits for its turn';
		return LATER[off(row)];
	}

	const waves = $derived(
		d.waves.length > 1
			? d.waves.map((w, i) => ({ name: w.name ?? `wave ${i + 1}`, at: along(axis, w.started_at) }))
			: []
	);
	const here = $derived(standing.live ? along(axis, now) : null);
	const to = (r: DeploymentRow) =>
		r.job
			? href({ screen: 'job', host: r.host, job: r.job.id })
			: href({ screen: 'machine', host: r.host });
</script>

<div class="lanes" style:--tail={tailed}>
	<div class="top">
		<span></span>
		<div class="axis" bind:clientWidth={width}>
			<div class="waves">
				{#each waves as w (w.name)}<span style:left="{w.at}%">{w.name}</span>{/each}
			</div>
			<Ruler {axis} {width} now={standing.live ? now : null} />
			{#if here !== null}
				<span class="now" style:left="{here}%">{clock(standing.elapsed)}</span>
			{/if}
		</div>
		<div class="tail">{@render head?.()}</div>
	</div>
	<div class="body">
		<div class="guides" aria-hidden="true">
			{#each waves as w (w.name)}<i style:left="{w.at}%"></i>{/each}
			{#if here !== null}<i class="line" style:left="{here}%"></i>{/if}
		</div>
		{#each lanes as { row, mark, share, bars, says } (row.host)}
			<div class="lane">
				<a class="who" href={href({ screen: 'machine', host: row.host })}>
					<Glyph state={mark} {share} />
					<span><b>{row.host}</b>{@render under?.(row)}</span>
				</a>
				<a class="track" href={to(row)} aria-label="{row.host}'s job">
					{#if says}<span class="says">{says}</span>{:else}<Bar
							{axis}
							segments={bars}
							{width}
						/>{/if}
				</a>
				<div class="tail">{@render tail(row)}</div>
			</div>
		{/each}
	</div>
</div>

<style>
	.lanes {
		--name: 168px;
	}

	.top,
	.lane {
		display: grid;
		grid-template-columns: var(--name) minmax(0, 1fr) var(--tail);
		gap: 20px;
	}

	.top {
		align-items: end;
		border-bottom: 1px solid var(--rule2);
	}

	.axis,
	.body,
	.track {
		position: relative;
	}

	.waves {
		position: relative;
		height: 20px;
		font-size: 13px;
		font-weight: 500;
	}

	.waves:empty {
		display: none;
	}

	.waves span {
		position: absolute;
		white-space: nowrap;
	}

	.now {
		position: absolute;
		bottom: 3px;
		padding: 1px 7px;
		border-radius: 5px;
		background: var(--acc);
		color: var(--on-tint);
		font-size: 13px;
		font-weight: 600;
		transform: translateX(-50%);
	}

	.guides {
		position: absolute;
		inset: 0 calc(var(--tail) + 20px) 0 calc(var(--name) + 20px);
		pointer-events: none;
	}

	.guides i {
		position: absolute;
		top: 0;
		bottom: 0;
		border-left: 1px solid var(--rule);
	}

	.guides .line {
		border-color: var(--acc);
	}

	.lane {
		align-items: center;
		min-height: 48px;
		border-bottom: 1px solid var(--rule);
	}

	.who {
		display: flex;
		align-items: center;
		gap: 10px;
		min-width: 0;
		padding: 7px 0;
	}

	.who span {
		min-width: 0;
		display: grid;
	}

	.who b {
		font-weight: 500;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.track {
		display: block;
		padding: 11px 0;
	}

	.says {
		position: relative;
		padding-right: 8px;
		color: var(--mute);
		background: var(--bg);
	}

	.tail {
		text-align: right;
		white-space: nowrap;
	}

	@media (hover: hover) {
		.who:hover b {
			text-decoration: underline;
			text-decoration-color: var(--rule2);
			text-underline-offset: 3px;
		}
	}
</style>
