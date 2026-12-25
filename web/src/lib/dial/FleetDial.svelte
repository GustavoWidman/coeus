<!--
	Machines around one ring, always in the same places, the name of each along its part.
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
		peek = $bindable(null)
	}: {
		sectors: Sector[];
		label: string;
		/** what the middle reads */
		children: Snippet;
		/** the machine pointed at */
		peek?: string | null;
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
		if (e.pointerType !== 'mouse') return;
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
		if (!by) return;
		const all = [...(el.parentElement?.querySelectorAll<SVGElement>('.sec') ?? [])];
		all[(all.indexOf(el as SVGElement) + by + all.length) % all.length].focus();
		e.preventDefault();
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
	{@attach touch}
	onpointerover={over}
	onpointerleave={() => (peek = null)}
	onfocusin={focus}
	onfocusout={() => (peek = null)}
	oncontextmenu={(e) => matchMedia('(pointer: coarse)').matches && e.preventDefault()}
>
	<svg viewBox="{-HALF} {-HALF} {HALF * 2} {HALF * 2}" role="group" aria-label={label}>
		{#each sectors as s, i (s.name)}
			<a
				class="sec"
				class:dim={!!peek && peek !== s.name}
				href={s.href}
				data-name={s.name}
				aria-label="{s.name}, {s.line}"
				onkeydown={keys}
			>
				{@render part(i)}
			</a>
		{/each}
	</svg>
	{#each rings as ring, i (sectors[i].name)}
		{#if ring.hand && !ring.hand.stopped}<Hand hand={ring.hand} width={ring.width} />{/if}
	{/each}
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

	.drawn {
		transition: opacity var(--t1) var(--e);
	}

	.dim .drawn {
		opacity: 0.28;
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
</style>
