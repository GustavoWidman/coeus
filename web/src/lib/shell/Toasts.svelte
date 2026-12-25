<script lang="ts">
	import Glyph from '#lib/dial/Glyph.svelte';
	import { dismiss, toasts } from './toasts.svelte.ts';
</script>

<div class="toasts" role="status">
	{#each toasts.list as t (t.id)}
		<button class="toast" class:leaving={t.leaving} onclick={() => dismiss(t.id)}>
			<Glyph state={t.state} /><span>{t.text}</span>
		</button>
	{/each}
</div>

<style>
	.toasts {
		position: fixed;
		z-index: 6;
		right: 24px;
		bottom: 24px;
		display: grid;
		gap: 8px;
		justify-items: end;
		pointer-events: none;
	}

	.toast {
		display: flex;
		align-items: center;
		gap: 10px;
		min-height: 42px;
		max-width: 440px;
		padding: 9px 16px 9px 12px;
		border-radius: var(--r2);
		background: var(--panel);
		box-shadow: var(--lift);
		font-weight: 500;
		pointer-events: auto;
		overflow-wrap: anywhere;
		animation: come var(--t3) var(--e);
	}

	.leaving {
		opacity: 0;
		transform: translateY(6px);
		transition:
			opacity var(--t3) var(--e),
			transform var(--t3) var(--e);
	}

	@keyframes come {
		from {
			opacity: 0;
			transform: translateY(10px);
		}
	}

	@media (max-width: 820px) {
		.toasts {
			left: 12px;
			right: 12px;
			bottom: calc(var(--tabs) + 12px);
			justify-items: stretch;
		}

		.toast {
			min-height: 50px;
			max-width: none;
		}
	}
</style>
