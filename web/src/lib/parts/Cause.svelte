<!-- Why a job failed, in the program's own words, and what can be done about it. -->
<script lang="ts">
	import Act from '#lib/control/Act.svelte';
	import { again, orders, retry } from '#lib/control/orders.svelte.ts';
	import { clock, names, short } from '#lib/derive/format.ts';
	import { cause as told, phase, stateOf } from '#lib/derive/job.ts';
	import { behind, status } from '#lib/derive/machine.ts';
	import { changes } from '#lib/derive/source.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { nav } from '#lib/nav/router.svelte.ts';
	import { href } from '#lib/nav/routes.ts';
	import { shown } from '#lib/log/text.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import { width } from '#lib/ui/width.svelte.ts';
	import type { CauseView, Hostname, JobCard } from '#lib/wire/types.ts';

	let {
		host,
		job,
		cause = null,
		at,
		show
	}: {
		host: Hostname;
		job: JobCard;
		/** read from the job's log; until it was, its last word is told alone */
		cause?: CauseView | null;
		/** when in the job it happened */
		at?: number;
		/** takes the page to the line it happened on */
		show?: () => void;
	} = $props();

	const card = $derived(fleet.machine(host));
	const s = $derived(card && status(card, fleet.progress[host], now.ms));
	/** the same thing ordered once more since, and how that stands */
	const later = $derived.by(() => {
		const st = card?.state;
		const wants = JSON.stringify(job.source);
		return [st?.running, st?.next, ...(st?.recent ?? [])].find(
			(j) => j && j.id > job.id && j.action === job.action && JSON.stringify(j.source) === wants
		);
	});
	const others = $derived(
		cause && cause.blocked.length > 3
			? [...cause.blocked.slice(0, 2), `${cause.blocked.length - 2} more`]
			: (cause?.blocked ?? [])
	);

	const still = $derived.by(() => {
		if (!changes(job.action)) return 'It was a preview, so the machine is as it was.';
		const st = card?.state;
		if (!st) return '';
		const runs = st.deployed?.kind === 'git' ? `${host} still runs ${short(st.deployed.rev)}` : '';
		const late = behind(st);
		return runs && `${runs}${late ? `, ${late} behind` : ''}.`;
	});
	/** the last of it says the most, and the whole of it is in the log */
	const excerpt = $derived(cause?.excerpt.slice(width.phone ? -5 : 0) ?? []);
	const says = $derived.by(() => {
		const code = cause?.exit_code ?? null;
		const when = at === undefined ? '' : `${clock(at)} into the job, while ${phase(job)}`;
		const how = [code === null ? '' : `Exit code ${code}`, when].filter(Boolean).join(', ');
		const kept = others.length ? `It kept ${names(others)} from being built.` : '';
		return [how && `${how}.`, kept, still].filter(Boolean).join(' ');
	});
</script>

<section class="alert cause">
	<h2>
		<Glyph state={stateOf(job)} />
		<span>{cause?.title ?? told(job) ?? 'It did not say why.'}</span>
	</h2>
	{#if cause?.why}<p class="why">{cause.why}</p>{/if}
	{#if excerpt.length}
		<pre>{excerpt.map((line) => shown(line).text).join('\n')}</pre>
	{/if}
	{#if says}<p class="sub">{says}</p>{/if}
	<div class="acts">
		{#if later}
			<a class="btn" href={href({ screen: 'job', host, job: later.id })}>
				<Glyph state={stateOf(later)} share={s?.share} size={16} />
				{stateOf(later) === 'running' && s
					? `trying again: ${s.line}`
					: `tried again as job ${later.id}: ${stateOf(later)}`}
			</a>
		{:else if orders.on && again(job.source)}
			<Act act="retry {host}" label="retry on {host}" run={() => retry(host, job)} primary />
		{/if}
		{#if show}
			<button class="btn" onclick={show}>show it in the log</button>
		{:else if nav.route.screen !== 'job'}
			<a class="btn" href={href({ screen: 'job', host, job: job.id })}>open job {job.id}</a>
		{/if}
	</div>
</section>

<style>
	.cause {
		max-width: 720px;
	}

	h2 {
		display: flex;
		gap: 10px;
		font-size: var(--s4);
		/* balanced lines break a version in half */
		text-wrap: wrap;
		overflow-wrap: anywhere;
	}

	h2 :global(svg) {
		margin-top: 2px;
	}

	.why {
		margin-top: 6px;
		overflow-wrap: anywhere;
	}

	pre {
		margin: 12px 0 0;
		padding: 10px 12px;
		border-radius: var(--r1);
		background: var(--bg2);
		font: 400 13px/20px var(--m);
		font-variant-ligatures: none;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}

	.sub {
		margin-top: 10px;
	}

	.acts {
		margin-top: 14px;
	}

	@media (max-width: 820px) {
		.acts :global(.btn) {
			flex: 1 1 auto;
		}
	}
</style>
