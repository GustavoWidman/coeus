<!-- One machine: what it runs, how loaded it is, what it did, and what it can go back to. -->
<script lang="ts">
	import { untrack } from 'svelte';
	import Act from '#lib/control/Act.svelte';
	import { catchUp, orders, reboot, rollback, thaw } from '#lib/control/orders.svelte.ts';
	import { sheet } from '#lib/control/sheet.svelte.ts';
	import { generations, olderJobs } from '#lib/data/past.ts';
	import { ago, clock, day, moment, share, short, span, time } from '#lib/derive/format.ts';
	import { cause, doing, elapsed, eta, stateOf, usual, went } from '#lib/derive/job.ts';
	import { behind, freeze, past, reboots, status } from '#lib/derive/machine.ts';
	import { also, changes, kind, origin, title } from '#lib/derive/source.ts';
	import Gauge from '#lib/dial/Gauge.svelte';
	import Glyph from '#lib/dial/Glyph.svelte';
	import JobDial from '#lib/dial/JobDial.svelte';
	import { nav } from '#lib/nav/router.svelte.ts';
	import { href, type Route } from '#lib/nav/routes.ts';
	import Cause from '#lib/parts/Cause.svelte';
	import Readout from '#lib/parts/Readout.svelte';
	import Screen from '#lib/shell/Screen.svelte';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import { width } from '#lib/ui/width.svelte.ts';
	import type { GenerationView, Hostname, JobCard } from '#lib/wire/types.ts';

	const host = (nav.route as Extract<Route, { screen: 'machine' }>).host as Hostname;
	const card = $derived(fleet.machine(host));
	const s = $derived(card && status(card, fleet.progress[host], now.ms));
	const st = $derived(card?.state ?? null);
	const v = $derived(fleet.vitals[host]);
	const awake = $derived(card?.link.kind === 'connected');
	const usually = $derived(usual(st ? past(st) : []));
	const busy = $derived(!!st && (!!st.running || !!st.next));
	const late = $derived(behind(st));
	const frozen = $derived(freeze(st, now.ms));
	let freezing = $state(false);

	const older = olderJobs(host);
	const near = $derived(st ? past(st) : []);
	const jobs = $derived.by(() => {
		const known = new Set(near.map((j) => j.id));
		return [...near, ...older.items.filter((j) => !known.has(j.id))].sort((a, b) => b.id - a.id);
	});

	const newest = $derived(st?.recent[0]?.id);
	$effect(() => {
		if (newest !== undefined) untrack(() => void older.meet(st!.recent));
	});

	const kept = generations(host);
	$effect(() => {
		// a new one appears as the machine switches to it
		void st?.generation;
		if (awake) void kept.load();
	});
	const FEW = 5;
	const MORE = 15;
	let many = $state(FEW);
	const all = $derived(kept.value?.generations ?? []);
	const shown = $derived(all.slice(0, many));

	const reason = $derived.by(() => {
		if (card?.link.kind !== 'unreachable' || card.link.reason.kind === 'offline') return '';
		return card.link.reason.detail;
	});

	const runs = $derived.by(() => {
		const d = st?.deployed;
		if (!d) return st?.generation ? { name: `generation ${st.generation}`, rev: '' } : null;
		return {
			name: title(d, fleet.commits),
			rev: also(d, fleet.commits) && d.kind === 'git' ? short(d.rev) : ''
		};
	});
	const facts = $derived.by((): [string, string][] => {
		if (!st) return [];
		const { follow } = st;
		const out: [string, string][] = [];
		if (follow)
			out.push([
				'follows',
				`${follow.git_ref}${follow.paused ? ', stopped for now' : late === null ? '' : late ? `, ${late} behind` : ', current'}`
			]);
		out.push(['system', st.system]);
		out.push(['coeus', st.version]);
		if (awake && v)
			out.push(['up', `${span(now.ms - v.booted_at)}, since ${day(v.booted_at, now.ms)}`]);
		return out;
	});

	const cut = $derived(s && (s.state === 'failed' || s.state === 'rolled back') ? s.job : null);

	const old = (g: GenerationView) =>
		[g.current && 'running', g.booted && !g.current && 'booted'].filter(Boolean).join(', ');
	const line = (job: JobCard) =>
		['failed', 'rolled back'].includes(stateOf(job))
			? (cause(job) ?? went(job, now.ms))
			: went(job, now.ms);
	const going = $derived(s?.word === 'rebooting');
	/** when the machine can do as it is told, if not now */
	const locked = $derived.by(() => {
		if (!awake || going) return `once ${host} is back`;
		if (frozen) return 'once it thaws';
		return busy ? 'after this job' : '';
	});
</script>

{#snippet restart(label: string)}
	<Act
		act="reboot {host}"
		{label}
		run={() => reboot(host)}
		pending="rebooting"
		disabled={!!locked}
		hold
	/>
{/snippet}

{#snippet offers()}
	{#if orders.on && (awake || going)}
		<div class="acts offers">
			{#if frozen}
				<Act
					act="thaw {host}"
					label="thaw {host}"
					run={() => thaw(host)}
					pending="thawing"
					disabled={!awake || going}
					hold
				/>
			{:else}
				{#if reboots(st)}{@render restart('reboot')}{/if}
				<button
					class="btn"
					disabled={!awake || going}
					onclick={() => sheet.open({ hosts: [host] })}
				>
					deploy to {host}
				</button>
				{#if s?.state === 'behind'}
					<Act act="catch up {host}" label="catch up" run={() => catchUp(host)} pending="looking" />
				{/if}
			{/if}
		</div>
	{/if}
{/snippet}

{#snippet gauges()}
	{#if v}
		{@const memory = share(v.memory_used, v.memory_total)}
		{@const disk = share(v.disk_used, v.disk_total)}
		<div class="gauges">
			{#if awake}
				<Gauge
					name="cpu"
					share={v.cpu}
					value="{Math.round(v.cpu * 100)}%"
					of="of {v.cores} cores"
					blocks={v.cores <= 16 ? v.cores : 8}
				/>
				<Gauge
					name="memory"
					share={v.memory_used / v.memory_total}
					value={memory[0]}
					of={memory[1]}
				/>
			{/if}
			<Gauge name="disk" share={v.disk_used / v.disk_total} value={disk[0]} of={disk[1]} />
		</div>
	{/if}
{/snippet}

<Screen title={host} narrow>
	{#if !card || !s}
		<h1>{host}</h1>
		<p class="sub empty">The fleet has no machine of this name.</p>
	{:else}
		<header>
			<div>
				<h1>{host}</h1>
				<p class="state">
					<Glyph state={s.state} share={s.share} />
					<span>
						<span class:run={s.state === 'running'}>
							{s.line}
						</span>{#if reboots(st) && s.word !== 'reboot' && s.word !== 'rebooting'}<span
								class="sub"
							>
								, waits for a reboot
							</span>{/if}
					</span>
				</p>
				{#if reason}<p class="sub">{reason}</p>{/if}
				{#if frozen}
					<p class="sub why">
						{origin(frozen.by)} froze it until {moment(frozen.until, now.ms)}{frozen.reason
							? `: ${frozen.reason}`
							: ''}
					</p>
				{/if}
			</div>
			{#if !width.phone}{@render offers()}{/if}
		</header>

		{#if st?.running && s.reading}
			{@const job = st.running}
			<a class="running" href={href({ screen: 'job', host, job: job.id })}>
				<div class="dial">
					<JobDial {job} reading={s.reading} {usually} label="{host} is {doing(s.reading)}">
						<Readout
							figure={clock(elapsed(job, now.ms))}
							line={doing(s.reading)}
							tint="running"
							under={eta(s.reading)}
						/>
					</JobDial>
				</div>
				<div>
					<h2>job {job.id}</h2>
					<p>{title(job.source, fleet.commits)}</p>
					<p class="sub">{kind(job.action, job.source)} by {origin(job.origin)}</p>
					<span class="in">read the log</span>
				</div>
			</a>
		{/if}
		{#if cut}<div class="cut"><Cause {host} job={cut} /></div>{/if}

		{#if width.phone}{@render offers()}{/if}

		{#if runs}
			<div class="two block">
				<section>
					<h2>runs</h2>
					<p class="what">
						{runs.name}{#if runs.rev}<span class="mono sub">{runs.rev}</span>{/if}
					</p>
					<dl class="facts">
						{#each facts as [name, value] (name)}
							<div>
								<dt>{name}</dt>
								<dd>{value}</dd>
							</div>
						{/each}
					</dl>
				</section>
				{@render gauges()}
			</div>
		{/if}

		{#if jobs.length}
			<section class="block">
				<h2>jobs</h2>
				<ul class="jobs">
					{#each jobs as job (job.id)}
						<li>
							<a href={href({ screen: 'job', host, job: job.id })}>
								<Glyph state={stateOf(job)} />
								<span class="main">
									<b>{title(job.source, fleet.commits)}</b>
									<span class="sub">
										{changes(job.action) ? '' : 'preview, '}{line(job)}
									</span>
								</span>
								<span class="sub end">{ago(job.finished_at ?? job.ordered_at, now.ms)}</span>
							</a>
						</li>
					{/each}
				</ul>
				{#if older.more && awake}
					<button class="in more" disabled={older.loading} onclick={() => older.next()}>
						{older.loading ? 'reading older jobs' : 'older jobs'}
					</button>
				{/if}
				{#if older.problem}<p class="sub">The older ones did not come: {older.problem}.</p>{/if}
			</section>
		{/if}

		{#if all.length}
			<section class="block">
				<h2>generations</h2>
				<ul class="gens">
					{#each shown as g (g.number)}
						<li>
							<b class="number">{g.number}</b>
							<span class="main">
								<span>{g.source ? title(g.source, fleet.commits) : 'not deployed by coeus'}</span>
								<span class="sub">
									{#if old(g)}<span class="tag">{old(g)}</span>{', '}{/if}{day(
										g.created_at,
										now.ms
									)} at {time(g.created_at)}{#if g.source?.kind === 'git'}, <span class="mono">
											{short(g.source.rev)}
										</span>{/if}
								</span>
							</span>
							{#if orders.on && !g.current}
								<Act
									act="roll back {host} {g.number}"
									label="roll back to {g.number}"
									run={() => rollback(host, g.number)}
									disabled={!!locked}
									hold
								/>
							{/if}
						</li>
					{/each}
				</ul>
				{#if all.length > many}
					<button class="in more" onclick={() => (many += MORE)}>older generations</button>
				{/if}
			</section>
		{:else if kept.problem && awake}
			<section class="block">
				<h2>generations</h2>
				<p class="sub">They could not be read: {kept.problem.text}.</p>
			</section>
		{/if}

		{#if orders.on && !frozen}
			<section class="block last">
				<div>
					<h2>freeze</h2>
					<p class="sub">
						Keeps deployments and reboots off {host} for a while.
						{#if !awake || going}Possible once {host} is back.{/if}
					</p>
				</div>
				<button class="btn" disabled={!awake || going} onclick={() => (freezing = true)}>
					freeze {host}
				</button>
			</section>
		{/if}

		{#if orders.on && (frozen || !(reboots(st) && (awake || going)))}
			<section class="block last">
				<div>
					<h2>reboot</h2>
					<p class="sub">
						{reboots(st) ? 'It waits for one.' : 'Nothing waits for one.'}
						{#if locked}Possible {locked}.{/if}
					</p>
				</div>
				{@render restart(`reboot ${host}`)}
			</section>
		{/if}
	{/if}
</Screen>

{#if freezing && card}
	{#await import('#lib/control/Freeze.svelte') then m}
		<m.default {card} close={() => (freezing = false)} />
	{/await}
{/if}

<style>
	header {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: 24px;
	}

	.empty {
		margin-top: 8px;
	}

	.running {
		display: grid;
		grid-template-columns: 300px minmax(0, 1fr);
		gap: 32px;
		align-items: center;
		margin-top: 20px;
	}

	.why {
		overflow-wrap: anywhere;
	}

	.cut {
		margin-top: 24px;
	}

	.what {
		font-weight: 500;
		text-wrap: pretty;
	}

	.what .sub {
		margin-left: 9px;
		font-weight: 400;
	}

	h2 {
		margin-bottom: 8px;
	}

	.facts {
		margin-top: 10px;
	}

	.gauges {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 132px));
		justify-content: space-between;
		align-content: center;
		gap: 14px;
	}

	.jobs li {
		border-top: 1px solid var(--rule);
	}

	.jobs a {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr) auto;
		gap: 0 12px;
		padding: 9px 10px;
		margin: 0 -10px;
		border-radius: var(--r1);
	}

	.jobs :global(.glyph) {
		margin-top: 1px;
	}

	.main {
		display: grid;
		min-width: 0;
	}

	.main b {
		font-weight: 500;
	}

	.main > * {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	.end {
		white-space: nowrap;
	}

	.more {
		padding: 12px 0;
		font-weight: 500;
	}

	.gens li {
		display: grid;
		grid-template-columns: 52px minmax(0, 1fr) auto;
		gap: 4px 12px;
		align-items: center;
		min-height: 58px;
		padding: 8px 0;
		border-top: 1px solid var(--rule);
	}

	.number {
		font-weight: 600;
	}

	.tag {
		color: var(--ink);
		font-weight: 500;
	}

	.last {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 16px 24px;
	}

	.last h2 {
		margin-bottom: 2px;
	}

	@media (hover: hover) {
		.jobs a:hover {
			background: var(--press);
		}
	}

	@media (max-width: 820px) {
		h1 {
			font-size: 30px;
		}

		.running {
			display: block;
			margin-top: 4px;
		}

		.offers {
			margin-top: 24px;
		}

		.running .dial {
			width: min(100%, 44vh);
			margin: 0 auto;
		}

		.running > :last-child {
			text-align: center;
		}

		.gauges {
			grid-template-columns: repeat(3, minmax(0, 1fr));
			gap: 10px;
			padding-top: 28px;
		}

		.jobs a {
			margin: 0;
			padding: 12px 0;
		}

		.jobs a:active {
			opacity: 0.5;
		}

		.main > * {
			white-space: normal;
			display: -webkit-box;
			-webkit-box-orient: vertical;
			-webkit-line-clamp: 2;
			line-clamp: 2;
		}

		.main .sub {
			font-size: 15px;
		}

		.gens li {
			grid-template-columns: minmax(0, 1fr) auto;
			padding: 12px 0;
		}

		.gens .main {
			grid-area: 2 / 1 / auto / 3;
		}

		.gens .number {
			font-size: 20px;
		}

		.last {
			display: grid;
		}
	}
</style>
