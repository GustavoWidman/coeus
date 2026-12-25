<!--
	One job around the whole ring. While it runs, each phase is as wide as it usually is long and
	keeps its place. Once it is over a full turn is the time it took, with its minutes marked.
-->
<script lang="ts">
	import type { Snippet } from 'svelte';
	import { course, reached, spent, stateOf, usual, type Reading } from '#lib/derive/job.ts';
	import type { JobCard } from '#lib/wire/types.ts';
	import { HALF, INNER, OUTER, place, point, ticks, whole, type Placed } from './geometry.ts';
	import Hand from './Hand.svelte';
	import { along } from './names.ts';
	import Ring from './Ring.svelte';
	import './tints.css';

	let {
		job,
		reading,
		usually,
		label,
		plain = false,
		children
	}: {
		job: JobCard | null;
		reading: Reading | null;
		usually: ReturnType<typeof usual>;
		label: string;
		/** the ring alone, out at the edge, around something larger */
		plain?: boolean;
		children: Snippet;
	} = $props();

	const inner = $derived(plain ? 176 : INNER);
	const outer = $derived(plain ? 198 : OUTER);
	const is = $derived(job ? stateOf(job) : 'done');
	const live = $derived(is === 'running' || is === 'waiting');
	const took = $derived(job && !live ? spent(job, 0) : []);

	/** a job whose log was not read yet has no phases, and its ring no parts */
	const spans = $derived.by(() => {
		if (!job) return [];
		if (live) return course(job).map((phase) => ({ phase, weight: usually[phase] }));
		if (!took.length) return [];
		const went = took.map((s) => ({ phase: s.phase, weight: Math.max(s.ms, 1) }));
		if (is === 'done') return went;
		const last = took[took.length - 1].phase;
		const ahead = course(job).slice(course(job).indexOf(last) + 1);
		return [...went, ...ahead.map((phase) => ({ phase, weight: usually[phase] }))];
	});
	const key = $derived(spans.map((s) => `${s.phase}${Math.round(s.weight)}`).join());
	// the same spans in a new list draw the same ring
	let known: { key: string; placed: Placed[] } = { key: '', placed: [] };
	const placed = $derived(
		known.key === key ? known.placed : (known = { key, placed: place(spans) }).placed
	);

	const stopped = $derived(
		!live && is !== 'done' && took.length ? took[took.length - 1].phase : null
	);
	const ring = $derived(
		placed.length
			? whole(
					placed,
					reading
						? { state: 'running', phase: reading.phase, within: reading.within }
						: { state: is, phase: stopped, within: 1 },
					inner,
					outer
				)
			: whole(
					[{ phase: 'preparing', weight: 1, from: 0, to: 360 }],
					{ state: 'done' },
					inner,
					outer
				)
	);

	const here = $derived(reading?.phase ?? stopped);
	const names = $derived(
		plain
			? []
			: placed.flatMap((p) => {
					const half = Math.min((p.to - p.from) / 2, 60);
					const at = along(p.phase, (p.from + p.to) / 2, half);
					if (!at || at.text !== p.phase) return [];
					const i = placed.indexOf(p);
					const reachedIt = here ? i <= placed.findIndex((x) => x.phase === here) : is === 'done';
					return [{ ...at, tint: p.phase === here ? is : reachedIt ? 'done' : 'later' }];
				})
	);

	/** whole minutes, or quarters of one, along the phases long enough to need them */
	const minutes = $derived.by(() => {
		if (plain || live || !took.length) return [];
		const total = took.reduce((sum, s) => sum + s.ms, 0) / 1000;
		const step = total > 1800 ? 600 : total > 480 ? 120 : total > 100 ? 60 : 15;
		const out: { d: string; x: number; y: number; text: string }[] = [];
		let from = 0;
		for (const [i, s] of took.entries()) {
			const secs = s.ms / 1000;
			const { from: a, to: b, phase } = placed[i];
			if (b - a > 40)
				for (let t = Math.ceil((from + 0.1) / step) * step; t < from + secs; t += step) {
					// the mark of where it stopped needs the room
					if (phase === stopped && from + secs - t < total * 0.06) continue;
					const angle = a + ((b - a) * (t - from)) / secs;
					const { x, y } = point(inner - 21, angle);
					const text = step < 60 ? `${t}` : `${t / 60}`;
					out.push({ d: ticks([angle], inner - 9, inner - 4), x, y: y + 4.5, text });
				}
			from += secs;
		}
		return out;
	});
	const id = $props.id();
</script>

<div class="dial">
	<svg viewBox="{-HALF} {-HALF} {HALF * 2} {HALF * 2}" role="img" aria-label={label}>
		<g class="drawn" class:rest={plain && is === 'done'}><Ring {ring} {inner} {outer} /></g>
		{#each names as n, i (i)}
			<path id="{id}-{i}" class="base" d={n.d} />
			<text class="name {n.tint}">
				<textPath href="#{id}-{i}" startOffset="50%" text-anchor="middle">{n.text}</textPath>
			</text>
		{/each}
		{#each minutes as m (m.text)}
			<path class="minute" d={m.d} /><text class="num" x={m.x} y={m.y}>{m.text}</text>
		{/each}
	</svg>
	{#if ring.hand && !ring.hand.stopped}
		<div class="hands" class:edge={plain}><Hand hand={ring.hand} width={ring.width} /></div>
	{/if}
	<div class="mid">{@render children()}</div>
</div>

<style>
	.dial {
		position: relative;
		aspect-ratio: 1;
		width: 100%;
		margin: 0 auto;
	}

	svg {
		display: block;
		width: 100%;
		height: 100%;
		overflow: visible;
	}

	.rest {
		opacity: 0.3;
	}

	.base {
		fill: none;
	}

	.name {
		font: 500 15px var(--f);
		fill: var(--ink2);
		letter-spacing: 0.01em;
	}

	.name.running {
		fill: var(--acc-t);
	}

	.name.failed {
		fill: var(--bad-t);
	}

	.name.later {
		fill: var(--mute);
	}

	.num {
		font: 500 14px var(--f);
		fill: var(--mute);
		text-anchor: middle;
	}

	.minute {
		stroke: var(--mute);
		stroke-width: 1.4;
	}

	.hands {
		position: absolute;
		inset: 0;
		pointer-events: none;
	}

	/* a ring drawn at the edge has its hand there too */
	.edge {
		inset: -8%;
	}

	.mid {
		position: absolute;
		inset: 0;
		display: grid;
		place-items: center;
		text-align: center;
	}
</style>
