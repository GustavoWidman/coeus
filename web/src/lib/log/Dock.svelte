<!--
	What a thumb reads the log with, in the tabs' place: the moment the page stands at, the next
	error, search, the rest in a sheet, and the job's time to drag along.
-->
<script lang="ts">
	import Seg from '#lib/control/Seg.svelte';
	import { telling, took } from '#lib/derive/builds.ts';
	import { clock, plural } from '#lib/derive/format.ts';
	import Dialog from '#lib/shell/Dialog.svelte';
	import { toast } from '#lib/shell/toasts.svelte.ts';
	import type { Axis, Segment } from '#lib/track/axis.ts';
	import Bar from '#lib/track/Bar.svelte';
	import Scrub from '#lib/track/Scrub.svelte';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { now } from '#lib/time/now.svelte.ts';
	import Icon from '#lib/ui/Icon.svelte';
	import type { BuildSpan } from '#lib/wire/types.ts';
	import type { View } from './view.svelte.ts';

	let {
		view,
		axis,
		segments,
		builds,
		search
	}: {
		view: View;
		axis: Axis;
		segments: Segment[];
		builds: readonly BuildSpan[];
		search: () => void;
	} = $props();

	/** builds the sheet lists before asking for the rest */
	const FIRST = 8;

	let more = $state(false);
	let every = $state(false);
	let width = $state(320);

	const errors = $derived((void view.version, view.listing.errors.length));
	const count = $derived((void view.version, view.listing.shown.length));
	const at = $derived(view.reached ? view.at : null);
	const phase = $derived.by(() => {
		const t = at ?? axis.from;
		return segments.find((s) => t < s.to && s.tone !== 'ahead')?.phase ?? segments.at(-1)?.phase;
	});
	const from = $derived(view.show.from);
	const sorted = $derived(more ? telling(builds, now.ms) : []);
	const only = (name: string | null) => {
		view.set({ from: name });
		more = false;
	};

	async function copy(text: () => Promise<void>, said: string) {
		more = false;
		try {
			await text();
			toast('done', said);
		} catch {
			toast('failed', 'The browser did not let coeus copy.');
		}
	}
	const line = () => navigator.clipboard.writeText(view.listing.lines[view.picked!].text);
</script>

<div class="dock">
	<div class="row">
		{#if view.picked !== null}
			<span class="at"><b>line {view.picked + 1}</b></span>
			<button class="btn" onclick={() => copy(line, 'line copied')}>copy line</button>
			<button class="ib" onclick={() => view.pick(null)} aria-label="let go of the line">
				<Icon name="close" />
			</button>
		{:else}
			<button class="at" onclick={() => view.to(0)} aria-label="to the start of the log">
				<b>{clock((at ?? axis.from) - axis.from)}</b>
				<span>{from ? 'one build' : (phase ?? '')}</span>
			</button>
			{#if errors}
				<button
					class="btn"
					onclick={() => view.error()}
					aria-label="next of {plural(errors, 'error')}"
				>
					<Glyph state="failed" size={17} />{errors}<Icon name="down" size={16} />
				</button>
			{/if}
			<button class="ib" onclick={() => view.follow()} aria-label="to the end">
				<span class:run={view.pinned}><Icon name="end" size={23} /></span>
			</button>
			<button class="ib" onclick={search} aria-label="search the log">
				<Icon name="search" size={23} />
			</button>
			<button class="ib" onclick={() => (more = true)} aria-label="what to show">
				<Icon name="lanes" size={24} />
			</button>
		{/if}
	</div>
	<div class="time" bind:clientWidth={width}>
		<Scrub {axis} {at} seek={(t, back) => view.seek(t, back)}>
			<div class="hold"><Bar {axis} {segments} {width} thin /></div>
		</Scrub>
	</div>
</div>

{#if more}
	<Dialog title="the log" close={() => (more = false)}>
		<Seg
			label="how much of it"
			options={[
				{ value: 'some', name: 'what matters' },
				{ value: 'all', name: 'everything' }
			]}
			bind:value={
				() => (view.show.details ? 'all' : 'some'), (v) => view.set({ details: v === 'all' })
			}
		/>
		<p class="sub note">Everything adds each path nix copies, and what it repeats.</p>
		<h3>only the lines of</h3>
		<ul>
			<li>
				<button class:on={!from} onclick={() => only(null)}><span>the whole job</span></button>
			</li>
			{#each every ? sorted : sorted.slice(0, FIRST) as b (b.line)}
				<li>
					<button class:on={from === b.name} onclick={() => only(b.name)}>
						<span class="mono">{b.name}</span>
						<span class="sub" class:bad={b.state === 'failed'}>
							{b.state === 'built' ? clock(took(b, now.ms)) : b.state}
						</span>
					</button>
				</li>
			{/each}
			{#if !every && sorted.length > FIRST}
				<li>
					<button onclick={() => (every = true)}>
						<span class="sub">all {plural(sorted.length, 'build')}</span>
					</button>
				</li>
			{/if}
		</ul>
		<button
			class="btn wide"
			onclick={() => copy(() => view.copy(), `${plural(count, 'line')} copied`)}
		>
			copy {plural(count, 'line')}
		</button>
	</Dialog>
{/if}

<style>
	.dock {
		position: fixed;
		z-index: 5;
		inset: auto 0 0;
		padding: 4px var(--pad) max(var(--safe), 10px);
		background: var(--bg);
		border-top: 1px solid var(--rule);
		view-transition-name: tabs;
	}

	.row {
		display: flex;
		align-items: center;
		gap: 4px;
		min-height: 52px;
	}

	.at {
		flex: 1;
		display: flex;
		align-items: baseline;
		gap: 9px;
		min-width: 0;
		min-height: 44px;
		align-items: center;
	}

	.at b {
		font-size: 20px;
		font-weight: 600;
		letter-spacing: -0.02em;
	}

	.at span {
		color: var(--mute);
	}

	.row .btn {
		min-height: 40px;
		padding: 0 10px;
	}

	.row .ib {
		width: 44px;
	}

	.row .ib:last-child {
		margin-right: -8px;
	}

	.hold {
		padding: 12px 0;
	}

	h3 {
		padding: 22px 0 6px;
	}

	.note {
		padding-top: 10px;
		font-size: 15px;
	}

	li button {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		width: 100%;
		min-height: 48px;
		border-top: 1px solid var(--rule);
		text-align: left;
	}

	li button > :first-child {
		overflow-wrap: anywhere;
	}

	li .on {
		font-weight: 600;
	}

	.wide {
		width: 100%;
		margin-top: 16px;
	}
</style>
