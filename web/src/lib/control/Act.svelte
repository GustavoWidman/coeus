<!--
	A button that gives an order. Everything it may read lies in one cell, so it never changes
	size, and an order that cannot be taken back has to be held down until it has filled,
	or, where nothing may move, for as long as it says so.
-->
<script lang="ts">
	import Glyph from '#lib/dial/Glyph.svelte';
	import { reduced } from '#lib/motion/reduced.ts';
	import { perform, reason, stage, type Said } from './acts.svelte.ts';

	let {
		act,
		label,
		run,
		pending = 'sending',
		done = 'sent',
		hold = false,
		primary = false,
		wide = false,
		here = false,
		disabled = false
	}: {
		/** what it does, the same wherever it is offered: `reboot lab` */
		act: string;
		label: string;
		run: () => Promise<Said>;
		pending?: string;
		done?: string;
		hold?: boolean;
		primary?: boolean;
		wide?: boolean;
		/** it lies in a dialog, and says over itself what went wrong */
		here?: boolean;
		disabled?: boolean;
	} = $props();

	const HOLD = 900;
	/** a press shorter than this was meant as a tap */
	const TAP = 350;
	/** a finger that moves this far, in px, scrolls or has changed its mind */
	const SLIP = 8;
	/** how long a press that cannot be held waits for the second one */
	const TWICE = 5000;
	// a finger has no pointer to rest on the button and find out
	const touch = matchMedia('(pointer: coarse)').matches;

	const id = $props.id();
	let holding = $state(false);
	let hint = $state(false);
	let pressed = 0;
	let from = { x: 0, y: 0 };
	/** the last press came from a pointer without a size, which no finger or mouse is */
	let bare = false;
	/** when it was pressed the first of two times */
	let asked = -Infinity;
	let timer: ReturnType<typeof setTimeout> | undefined;
	let hinting: ReturnType<typeof setTimeout> | undefined;

	const is = $derived(stage(act));
	/** a list may hold dozens of these, of which hardly any is ever pressed */
	let used = $state(false);
	$effect.pre(() => {
		if (is !== 'idle') used = true;
	});
	const face = $derived(is === 'idle' && (holding ? reduced() : hint) ? 'hint' : is);

	const why = $derived(here ? reason(act) : '');

	let alive = true;
	function send() {
		const sent = act;
		return perform(sent, run, () => here && alive && act === sent);
	}

	function press() {
		if (holding || disabled || is !== 'idle') return;
		holding = true;
		pressed = performance.now();
		timer = setTimeout(() => {
			holding = false;
			hint = false;
			send();
		}, HOLD);
	}

	function release() {
		if (!holding) return;
		clearTimeout(timer);
		holding = false;
		if (performance.now() - pressed > TAP) return;
		hint = true;
		clearTimeout(hinting);
		hinting = setTimeout(() => (hint = false), 1600);
	}

	function down(e: PointerEvent) {
		if (!hold || e.button !== 0) return;
		(e.currentTarget as Element).setPointerCapture(e.pointerId);
		from = { x: e.clientX, y: e.clientY };
		bare = !e.width && !e.height;
		press();
	}

	function slide(e: PointerEvent) {
		if (holding && Math.hypot(e.clientX - from.x, e.clientY - from.y) > SLIP) release();
	}

	let keyed = false;
	function key(e: KeyboardEvent) {
		if (!hold || (e.key !== ' ' && e.key !== 'Enter')) return;
		e.preventDefault();
		keyed = true;
		if (e.type === 'keyup') release();
		else if (!e.repeat) press();
	}

	function click(e: MouseEvent) {
		if (!hold) return send();
		// a screen reader or a switch cannot hold, so it confirms by pressing twice. it clicks
		// without a press before, or with one from a pointer that has no size
		const held = !bare && e.detail !== 0;
		bare = false;
		if (held || keyed) return void (keyed = false);
		if (disabled || is !== 'idle') return;
		const at = performance.now();
		const again = at - asked < TWICE;
		asked = again ? -Infinity : at;
		hint = !again;
		clearTimeout(hinting);
		if (again) send();
		else hinting = setTimeout(() => (hint = false), TWICE);
	}

	$effect(() => () => {
		alive = false;
		clearTimeout(timer);
		clearTimeout(hinting);
	});
</script>

{#snippet offers()}
	<span class:on={face === 'idle'}>{hold && touch ? `hold to ${label}` : label}</span>
	{#if hold}<span class:on={face === 'hint'} aria-hidden={face !== 'hint'}>keep holding</span>{/if}
{/snippet}
{#snippet faces()}
	<span class="faces">
		{@render offers()}
		<span class:on={face === 'pending'} aria-hidden={face !== 'pending'}>
			<i class="turn">
				{#if used}<Glyph state="running" share={0.3} size={15} />{/if}
			</i>{pending}
		</span>
		<span class:on={face === 'done'} aria-hidden={face !== 'done'}>
			<i>
				{#if used}<Glyph state="done" size={15} />{/if}
			</i>{done}
		</span>
		<span class:on={face === 'failed'} aria-hidden={face !== 'failed'}>
			<i>
				{#if used}<Glyph state="failed" size={15} />{/if}
			</i>failed
		</span>
	</span>
{/snippet}

{#if here}<p class="why" role="alert">{why}</p>{/if}
<button
	class="btn"
	class:primary
	class:wide
	class:hold
	class:holding
	data-act={act}
	{disabled}
	aria-disabled={is !== 'idle'}
	aria-describedby={hold ? `${id}-how` : undefined}
	onclick={click}
	onpointerdown={down}
	onpointermove={slide}
	onpointerup={release}
	onpointercancel={release}
	onkeydown={key}
	onkeyup={key}
	onblur={release}
	oncontextmenu={(e) => hold && e.preventDefault()}
>
	{@render faces()}
	{#if hold}<span class="fill faces" aria-hidden="true">{@render offers()}</span>{/if}
</button>
{#if hold}<span id="{id}-how" hidden>hold it down, or press it twice</span>{/if}

<style>
	.btn {
		overflow: hidden;
	}

	.wide {
		width: 100%;
	}

	.why:not(:empty) {
		padding-bottom: 12px;
		font-weight: 500;
		overflow-wrap: anywhere;
	}

	/* a finger may still scroll the page from here */
	.hold {
		touch-action: pan-y;
	}

	.faces {
		display: grid;
		place-items: center;
	}

	.faces > span {
		grid-area: 1 / 1;
		display: inline-flex;
		align-items: center;
		gap: 7px;
		opacity: 0;
		transition: opacity var(--t1) var(--e);
	}

	.faces > .on {
		opacity: 1;
	}

	.btn :global(.glyph) {
		color: inherit;
	}

	i {
		display: flex;
		width: 15px;
	}

	.turn {
		animation: turn 1s linear infinite;
	}

	.btn:not([aria-disabled='true']) .turn {
		animation: none;
	}

	.fill {
		position: absolute;
		inset: 0;
		background: var(--bad);
		color: var(--on-tint);
		clip-path: inset(0 100% 0 0);
		transition: clip-path 200ms var(--e);
	}

	.holding .fill {
		clip-path: inset(0);
		transition: clip-path 900ms linear;
	}

	@keyframes turn {
		to {
			transform: rotate(360deg);
		}
	}
</style>
