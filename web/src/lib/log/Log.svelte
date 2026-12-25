<!--
	A job's log. Every line has its place whether it is drawn or not, so the page is as tall as
	the log from the start and only what is near the window is in it.
-->
<script lang="ts">
	import { clock, plural } from '#lib/derive/format.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import { width } from '#lib/ui/width.svelte.ts';
	import type { LogLine, Ms } from '#lib/wire/types.ts';
	import { rows } from './text.ts';
	import { COLUMNS, type View } from './view.svelte.ts';

	let { view, started }: { view: View; started: Ms } = $props();

	const { listing } = $derived(view);
	const shape = $derived(width.phone ? COLUMNS.phone : COLUMNS.desktop);

	$effect(() => {
		void view.job.count;
		view.take();
	});

	interface Drawn {
		i: number;
		line: LogLine;
		top: number;
		/** the time, where it is not the one of the line above */
		time: string;
		/** what printed it, where that changes */
		from: string | null;
	}

	const time = (line: LogLine) => clock(line.at - started);

	const drawn = $derived.by((): Drawn[] => {
		void view.version;
		const { shown, lines } = listing;
		const out: Drawn[] = [];
		for (let place = view.first; place <= Math.min(view.last, shown.length - 1); place++) {
			const i = shown[place];
			const line = lines[i];
			const before = lines[shown[place - 1]];
			const same = before && before.kind !== 'phase' && time(before) === time(line);
			out.push({
				i,
				line,
				top: listing.top(place),
				time: same ? '' : time(line),
				from: listing.named(place) && !view.show.from ? line.from : null
			});
		}
		return out;
	});

	const mark = (tag: 'i' | 'mark', text: string) => {
		const el = document.createElement(tag);
		el.textContent = text;
		return el;
	};

	/** how each element's line was last written; its text stays the same for good */
	const written = new WeakMap<HTMLElement, string>();

	/**
	 * Writes a line's rows into its element by hand, with no node that is not one of its own: a
	 * template would leave several more behind on each of the hundreds of lines in the page.
	 */
	const write = (i: number) => (el: HTMLElement) => {
		const { query } = view.show;
		const at = listing.hits[view.hit] === i;
		const as = `${listing.cols} ${at} ${query}`;
		if (written.get(el) === as) return;
		written.set(el, as);
		const nodes = rows(listing.text(i), listing.cols, query).flatMap((row, k) => [
			...(k ? [document.createElement('br'), document.createElement('s')] : []),
			...row.map(({ text, hit, dim }) => {
				if (!hit) return dim ? mark('i', text) : text;
				const found = mark('mark', text);
				found.classList.toggle('at', at);
				return found;
			})
		]);
		el.replaceChildren(...nodes);
	};

	const height = $derived((void view.version, listing.height));
	const count = $derived((void view.version, listing.shown.length));

	/** a phase's heading says how long the phase took, or has so far */
	function phase(i: number) {
		const { lines } = listing;
		const next = lines.findIndex((l, k) => k > i && l.kind === 'phase');
		const end =
			next < 0 && !view.job.over ? Math.max(now.ms, lines.at(-1)!.at) : lines.at(next)!.at;
		return { took: clock(end - lines[i].at), lines: (next < 0 ? lines.length : next) - i - 1 };
	}

	/** copies lines as they were printed, without the breaks and the columns the view adds */
	function copy(e: ClipboardEvent) {
		const selection = getSelection();
		if (!selection?.rangeCount) return;
		const picked = selection.getRangeAt(0).cloneContents();
		const lines = [...picked.querySelectorAll('.text')];
		const text = lines.length ? lines.map((l) => l.textContent).join('\n') : picked.textContent;
		if (!text) return;
		e.clipboardData?.setData('text/plain', text);
		e.preventDefault();
	}

	const pick = (i: number) => {
		if (!getSelection()?.isCollapsed) return;
		view.pick(view.picked === i ? null : i);
	};
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div
	class="log"
	class:one={!!view.show.from}
	style:--beside="{shape.beside + (view.show.from ? 0 : shape.from)}px"
	{@attach view.attach}
	oncopy={copy}
>
	<div class="probe" aria-hidden="true"><span data-probe>{'0'.repeat(100)}</span></div>
	<div class="lines" style:height="{height}px">
		{#each drawn as { i, line, top, time, from } (i)}
			{#if line.kind === 'phase'}
				{@const p = phase(i)}
				{@const folded = view.show.folded.has(i)}
				<button
					class="phase"
					style:top="{top}px"
					aria-expanded={!folded}
					onclick={() => view.fold(i)}
				>
					<span class="turn" class:folded><Icon name="down" size={16} /></span>
					<b>{line.text}</b><span>{p.took}</span>
					{#if folded}<span>{plural(p.lines, 'line')}</span>{/if}
				</button>
			{:else}
				<div
					class="line {line.kind}"
					class:picked={view.picked === i}
					class:named={!!from}
					style:top="{top}px"
					data-line={i}
					data-n={i + 1}
					data-at={time}
					onclick={() => pick(i)}
				>
					{#if from}<span class="from">{from}</span>{/if}
					<span class="text" {@attach write(i)}></span>
				</div>
			{/if}
		{/each}
	</div>
	<p class="end">
		{#if view.job.problem && !view.job.over}
			The log stopped coming: {view.job.problem}.
		{:else if !view.job.ready}
			reading the log
		{:else if view.job.over}
			{#if view.show.from && !count}{view.show.from} printed nothing{:else}
				end of the log, {plural(count, 'line')}{/if}
		{:else}
			<i class="beat"></i>more as it comes
		{/if}
	</p>
</div>

<style>
	.log {
		position: relative;
		contain: layout;
		font: 400 13px/20px var(--m);
		font-variant-ligatures: none;
		letter-spacing: 0;
	}

	/* a text to measure, clipped so that its length is never the page's */
	.probe {
		position: absolute;
		width: 0;
		overflow: hidden;
		visibility: hidden;
		white-space: pre;
		pointer-events: none;
	}

	.lines {
		position: relative;
		contain: size layout;
	}

	.line,
	.phase {
		position: absolute;
		left: 0;
		right: 0;
	}

	.phase {
		display: flex;
		align-items: center;
		gap: 10px;
		height: 40px;
		padding-top: 8px;
		font: 400 14px var(--f);
		color: var(--mute);
	}

	.phase b {
		font-weight: 600;
		color: var(--ink);
	}

	.turn {
		display: flex;
		transition: transform var(--t1) var(--e);
	}

	.folded {
		transform: rotate(-90deg);
	}

	.line {
		padding-left: var(--beside);
		border-radius: 4px;
		color: var(--ink2);
	}

	/* its number and its time */
	.line::before,
	.line::after,
	.from {
		position: absolute;
		top: 0;
		color: var(--mute);
	}

	.line::before {
		content: attr(data-n);
		left: 0;
		width: 44px;
		text-align: right;
		opacity: 0.7;
	}

	.line::after {
		content: attr(data-at);
		left: 52px;
		width: 40px;
		text-align: right;
	}

	.from {
		left: 104px;
		width: 184px;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.text {
		display: block;
		white-space: pre;
	}

	/* a row that goes on with the line above it */
	.text :global(s) {
		display: inline-block;
		width: 2ch;
	}

	.from {
		user-select: none;
		-webkit-user-select: none;
	}

	.text :global(i) {
		font-style: normal;
		color: var(--mute);
	}

	.note,
	.build,
	.done {
		color: var(--ink);
	}

	.done,
	.failed {
		font-weight: 600;
	}

	.fetch {
		color: var(--mute);
	}

	.warning {
		color: var(--warn-t);
		background: color-mix(in oklch, var(--warn) 9%, transparent);
	}

	.error,
	.failed {
		color: var(--bad-t);
		background: color-mix(in oklch, var(--bad) 8%, transparent);
	}

	.picked {
		background: var(--bg2);
		box-shadow: inset 2px 0 0 var(--ink);
	}

	.picked.error,
	.picked.failed {
		background: color-mix(in oklch, var(--bad) 17%, transparent);
		box-shadow: inset 2px 0 0 var(--bad);
	}

	.text :global(mark) {
		color: inherit;
		background: color-mix(in oklch, var(--warn) 45%, transparent);
		border-radius: 2px;
	}

	.text :global(.at) {
		background: var(--ink);
		color: var(--on-ink);
	}

	.end {
		padding: 14px 0 48px;
		font: 400 var(--s2) / 1.45 var(--f);
		color: var(--mute);
	}

	.beat {
		display: inline-block;
		width: 7px;
		height: 7px;
		margin-right: 9px;
		border-radius: 50%;
		background: var(--acc);
		vertical-align: 2px;
		animation: beat 2s ease-in-out infinite;
	}

	/* unseen under a dialog, it would have the page styled again for each blink of a caret there */
	:global(html:has(dialog[open])) .beat {
		animation: none;
	}

	@keyframes beat {
		50% {
			opacity: 0.3;
		}
	}

	@media (hover: hover) {
		.line:not(.picked):not(.error):not(.failed):not(.warning):hover {
			background: var(--press);
		}
	}

	@media (max-width: 820px) {
		.log {
			line-height: 19px;
		}

		.phase {
			height: 46px;
			font-size: 15px;
		}

		.line::before {
			content: none;
		}

		.line::after {
			left: 0;
			width: 36px;
		}

		.from {
			top: 6px;
			left: var(--beside);
			right: 0;
			width: auto;
		}

		.named {
			padding-top: 24px;
		}

		.named::after {
			top: 24px;
		}

		.end {
			padding-bottom: 28px;
		}
	}
</style>
