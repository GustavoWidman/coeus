<!--
	Machines around one ring, always in the same places. Where there is room each has its name
	and what it does written beside it, otherwise its name runs along the ring.
-->
<script lang="ts" module>
	import type { Stand } from './geometry.ts';

	export interface Sector {
		name: string;
		/** what it does, in a few words */
		line: string;
		stand: Stand;
		href?: string;
	}
</script>

<script lang="ts">
	import type { Snippet } from 'svelte';
	import { PHASES, TYPICAL } from '#lib/derive/job.ts';
	import { go } from '#lib/nav/router.svelte.ts';
	import { parse } from '#lib/nav/routes.ts';
	import { HALF, INNER, OUTER, sector, wedge } from './geometry.ts';
	import Hand from './Hand.svelte';
	import { along } from './names.ts';
	import Ring from './Ring.svelte';
	import './tints.css';

	let {
		sectors,
		label,
		children,
		peek = $bindable(null),
		beside = false,
		picked,
		pick
	}: {
		sectors: Sector[];
		label: string;
		/** what the middle reads */
		children: Snippet;
		/** the machine pointed at */
		peek?: string | null;
		/** names stand beside the ring where it is wide enough */
		beside?: boolean;
		/** the machines chosen, where the dial is there to choose them */
		picked?: ReadonlySet<string>;
		pick?: (name: string) => void;
	} = $props();

	const id = $props.id();
	const weights = PHASES.map((p) => TYPICAL[p]);

	const step = $derived(360 / sectors.length);
	const placed = $derived.by(() => {
		const gap = Math.min(4.6, step * 0.12);
		const n = Math.max(8, Math.round((step - gap - 3) / 2));
		return sectors.map((s, i) => {
			const mid = i * step;
			const [a, b] = [mid - step / 2 + gap / 2, mid + step / 2 - gap / 2];
			return { mid, n, a, b, hit: wedge(104, HALF, mid - step / 2, mid + step / 2), name: s.name };
		});
	});
	const rings = $derived(
		sectors.map((s, i) => sector(placed[i].a, placed[i].b, placed[i].n, s.stand, weights))
	);
	const names = $derived(placed.map((p) => along(p.name, p.mid, step / 2)));

	/** where a name beside the ring goes: its side, and its place in percent */
	const spots = $derived(
		placed.map(({ mid }) => {
			const x = Math.sin((mid * Math.PI) / 180);
			const y = -Math.cos((mid * Math.PI) / 180);
			const side = x > 0.2 ? 'r' : x < -0.2 ? 'l' : y < 0 ? 'u' : 'd';
			const at = (v: number) => (50 + (v * 17700) / 402).toFixed(2);
			return { side, left: `${at(x)}%`, top: `${at(y)}%` };
		})
	);

	/** the machine whose part of the ring is under a point of the window */
	function under(el: Element, x: number, y: number): string | null {
		const box = el.getBoundingClientRect();
		const dx = x - box.left - box.width / 2;
		const dy = y - box.top - box.height / 2;
		const far = Math.hypot(dx, dy) / (box.width / 2);
		if (far < 0.5 || far > 1.12) return null;
		const angle = ((Math.atan2(dx, -dy) * 180) / Math.PI + 360) % 360;
		return sectors[Math.round(angle / step) % sectors.length]?.name ?? null;
	}

	/** a finger that rests on the ring reads the machine under it, and slides from one to the next */
	function touch(el: HTMLElement) {
		if (pick) return;
		let start: { x: number; y: number } | null = null;
		let reading = false;
		let timer: ReturnType<typeof setTimeout> | undefined;
		const stop = () => {
			clearTimeout(timer);
			start = null;
			reading = false;
			peek = null;
		};
		const down = (e: TouchEvent) => {
			if (e.touches.length > 1) return stop();
			const { clientX: x, clientY: y } = e.touches[0];
			const on = under(el, x, y);
			if (!on) return;
			start = { x, y };
			timer = setTimeout(() => {
				reading = true;
				peek = on;
			}, 180);
		};
		const move = (e: TouchEvent) => {
			if (!start) return;
			const { clientX: x, clientY: y } = e.touches[0];
			if (!reading) {
				if (Math.hypot(x - start.x, y - start.y) > 8) stop();
				return;
			}
			e.preventDefault();
			peek = under(el, x, y);
		};
		const up = (e: TouchEvent) => {
			const to = reading && sectors.find((s) => s.name === peek)?.href;
			if (reading) e.preventDefault();
			stop();
			const route = to && parse(to);
			if (route) go(route);
		};
		el.addEventListener('touchstart', down, { passive: true });
		el.addEventListener('touchmove', move, { passive: false });
		el.addEventListener('touchend', up, { passive: false });
		el.addEventListener('touchcancel', stop);
		return () => {
			clearTimeout(timer);
			el.removeEventListener('touchstart', down);
			el.removeEventListener('touchmove', move);
			el.removeEventListener('touchend', up);
			el.removeEventListener('touchcancel', stop);
		};
	}

	const over = (e: PointerEvent) => {
		if (e.pointerType !== 'mouse' || pick) return;
		const on = e.target instanceof Element ? e.target.closest('[data-name]') : null;
		peek = on?.getAttribute('data-name') ?? null;
	};
	const focus = (e: FocusEvent) => {
		const on = e.target instanceof Element && e.target.matches(':focus-visible') ? e.target : null;
		peek = on?.getAttribute('data-name') ?? null;
	};

	/** the arrows go round the ring */
	function keys(e: KeyboardEvent) {
		const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
		const el = e.currentTarget as Element;
		if (by) {
			const all = [...(el.parentElement?.querySelectorAll<SVGElement>('.sec') ?? [])];
			all[(all.indexOf(el as SVGElement) + by + all.length) % all.length].focus();
			e.preventDefault();
		} else if (pick && (e.key === ' ' || e.key === 'Enter')) {
			e.preventDefault();
			pick(el.getAttribute('data-name')!);
		}
	}
</script>

{#snippet part(i: number)}
	{@const s = sectors[i]}
	<path class="hit" d={placed[i].hit} />
	<g class="drawn">
		<Ring ring={rings[i]} />
		{#if names[i]}
			<path id="{id}-{i}" class="base" d={names[i].d} />
			<text class="name {s.stand.state}">
				<textPath href="#{id}-{i}" startOffset="50%" text-anchor="middle">{names[i].text}</textPath>
			</text>
		{/if}
	</g>
	<path class="focus" d={wedge(INNER - 14, OUTER + 7, placed[i].a - 1, placed[i].b + 1)} />
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
	class="dial"
	class:beside
	{@attach touch}
	onpointerover={over}
	onpointerleave={() => (peek = null)}
	onfocusin={focus}
	onfocusout={() => (peek = null)}
	oncontextmenu={(e) => matchMedia('(pointer: coarse)').matches && e.preventDefault()}
>
	<svg viewBox="{-HALF} {-HALF} {HALF * 2} {HALF * 2}" role="group" aria-label={label}>
		{#each sectors as s, i (s.name)}
			{@const dim = !!peek && peek !== s.name}
			{#if pick}
				<g
					class="sec"
					class:unpicked={!picked?.has(s.name)}
					role="checkbox"
					tabindex="0"
					aria-checked={picked?.has(s.name) ?? false}
					aria-label={s.name}
					data-name={s.name}
					onclick={() => pick(s.name)}
					onkeydown={keys}
				>
					{@render part(i)}
				</g>
			{:else}
				<a
					class="sec"
					class:dim
					href={s.href}
					data-name={s.name}
					aria-label="{s.name}, {s.line}"
					onkeydown={keys}
				>
					{@render part(i)}
				</a>
			{/if}
		{/each}
	</svg>
	{#each rings as ring, i (sectors[i].name)}
		{#if ring.hand && !ring.hand.stopped}<Hand hand={ring.hand} width={ring.width} />{/if}
	{/each}
	{#if beside}
		<div class="calls" aria-hidden="true">
			{#each sectors as s, i (s.name)}
				<a
					class="call {spots[i].side}"
					class:dim={!!peek && peek !== s.name}
					style:left={spots[i].left}
					style:top={spots[i].top}
					href={s.href}
					tabindex="-1"
					data-name={s.name}
				>
					<b>{s.name}</b>
					<span class={s.stand.state}>{s.line}</span>
				</a>
			{/each}
		</div>
	{/if}
	<div class="mid">{@render children()}</div>
</div>

<style>
	.dial {
		position: relative;
		aspect-ratio: 1;
		width: 100%;
		margin: 0 auto;
		user-select: none;
		-webkit-user-select: none;
		-webkit-touch-callout: none;
	}

	svg {
		display: block;
		width: 100%;
		height: 100%;
		overflow: visible;
	}

	.sec {
		cursor: pointer;
		outline: none;
	}

	.hit {
		fill: transparent;
	}

	.drawn,
	.call {
		transition: opacity var(--t1) var(--e);
	}

	.dim .drawn,
	.dim.call,
	.unpicked .drawn {
		opacity: 0.28;
	}

	.unpicked .drawn {
		opacity: 0.35;
	}

	.focus {
		fill: none;
		stroke: var(--acc);
		stroke-width: 1.6;
		stroke-linejoin: round;
		opacity: 0;
		pointer-events: none;
	}

	.sec:focus-visible .focus {
		opacity: 1;
	}

	.base {
		fill: none;
	}

	.name {
		font: 500 15px var(--f);
		fill: var(--ink2);
		letter-spacing: 0.01em;
		pointer-events: none;
	}

	.name.failed {
		fill: var(--bad-t);
	}

	.name.running {
		fill: var(--acc-t);
	}

	.name.asleep,
	.name.waiting,
	.name.unreachable {
		fill: var(--mute);
	}

	.calls {
		display: none;
	}

	.mid {
		position: absolute;
		inset: 0;
		display: grid;
		place-items: center;
		pointer-events: none;
		text-align: center;
	}

	.mid > :global(*) {
		pointer-events: auto;
	}

	/* a pointer on the way to the middle crosses no name */
	.call {
		position: absolute;
		display: grid;
		white-space: nowrap;
		line-height: 1.35;
	}

	.call b {
		font-size: 16px;
		font-weight: 600;
	}

	.call span {
		color: var(--mute);
	}

	.call .running {
		color: var(--acc-t);
	}

	.call .failed {
		color: var(--bad-t);
	}

	.r {
		transform: translateY(-50%);
	}

	.l {
		text-align: right;
		transform: translate(-100%, -50%);
	}

	.u {
		text-align: center;
		transform: translate(-50%, -100%);
	}

	.d {
		text-align: center;
		transform: translateX(-50%);
	}

	@container dial (min-width: 690px) {
		.beside {
			width: 600px;
		}

		.beside .name {
			display: none;
		}

		.calls {
			display: block;
		}
	}
</style>
