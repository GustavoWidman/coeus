<!-- One deployment in a list. `long` has the columns a page of them has room for. -->
<script lang="ts">
	import { result, standing } from '#lib/derive/deployment.ts';
	import { ago, clock, plural, time } from '#lib/derive/format.ts';
	import { cause } from '#lib/derive/job.ts';
	import { also, by, kind, title } from '#lib/derive/source.ts';
	import Glyph from '#lib/dial/Glyph.svelte';
	import { href } from '#lib/nav/routes.ts';
	import { fleet } from '#lib/stream/fleet.svelte.ts';
	import { now } from '#lib/time/now.svelte.ts';
	import type { DeploymentView } from '#lib/wire/types.ts';

	let { d, long = false }: { d: DeploymentView; long?: boolean } = $props();

	const find = (host: string) => ({
		card: fleet.machine(host),
		progress: fleet.progress[host as keyof typeof fleet.progress]
	});
	const s = $derived(standing(d, find, now.ms));
	const share = $derived(s.slowest ? s.elapsed / (s.elapsed + s.slowest.left) : 0);
	const what = $derived(kind(d.action, d.source));
	const bad = $derived(s.state === 'failed' && !s.live);
	const why = $derived(s.live ? null : s.failed.map((r) => r.job && cause(r.job)).find(Boolean));
</script>

<a class="row" class:long href={href({ screen: 'deployment', order: d.order })}>
	<Glyph state={s.state} {share} />
	<span class="main">
		<b>{title(d.source, fleet.commits)}</b>
		<span class="sub">
			{#if !long && what !== 'deploy'}{what},{/if}
			<span class:bad class:run={s.state === 'running'}>{result(d, s)}</span>
			{#if !s.live && !long && s.elapsed}<span>in {clock(s.elapsed)}</span>{/if}
			{#if why && long}<span class="why">{why}</span>{/if}
		</span>
	</span>
	{#if long}
		<span class="desk sub line"><span class="mono">{also(d.source, fleet.commits)}</span></span>
		<span class="desk sub by">{what} by {by(d.origin)}</span>
		<span class="desk sub end">{plural(s.ordered.length, 'machine')}</span>
		<span class="desk sub end">{s.elapsed ? clock(s.elapsed) : ''}</span>
	{/if}
	<span class="sub end">{long ? time(d.ordered_at) : ago(d.ordered_at, now.ms)}</span>
</a>

<style>
	.row {
		display: grid;
		grid-template-columns: auto minmax(0, 1fr) auto;
		gap: 0 12px;
		padding: 10px;
		margin: 0 -10px;
		border-radius: var(--r1);
	}

	.row :global(.glyph) {
		margin-top: 1px;
	}

	.main {
		display: grid;
		gap: 1px;
		min-width: 0;
	}

	b {
		font-weight: 500;
	}

	.end {
		text-align: right;
		white-space: nowrap;
	}

	.sub .bad {
		color: var(--bad-t);
	}

	.sub .run {
		color: var(--acc-t);
	}

	.why::before {
		content: ', ';
		margin-left: -0.25em;
	}

	.line,
	.by {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}

	@media (min-width: 821px) {
		b,
		.long .main .sub {
			overflow: hidden;
			text-overflow: ellipsis;
			white-space: nowrap;
		}

		.long {
			grid-template-columns: 18px minmax(0, 1fr) 176px 150px 84px 52px 48px;
			align-items: center;
		}

		.long :global(.glyph) {
			margin: 0;
		}
	}

	@media (max-width: 1100px) and (min-width: 821px) {
		.long {
			grid-template-columns: 18px minmax(0, 1fr) 176px 84px 52px 48px;
		}

		.by {
			display: none;
		}
	}

	@media (max-width: 820px) {
		.row {
			padding: 13px 0;
			margin: 0;
			border-radius: 0;
		}

		.main b {
			text-wrap: pretty;
			display: -webkit-box;
			-webkit-box-orient: vertical;
			-webkit-line-clamp: 2;
			line-clamp: 2;
			overflow: hidden;
		}

		.sub {
			font-size: 15px;
		}

		.row:active {
			opacity: 0.5;
		}
	}

	@media (hover: hover) {
		.row:hover {
			background: var(--press);
		}
	}
</style>
