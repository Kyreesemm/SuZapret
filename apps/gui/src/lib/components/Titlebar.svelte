<!-- Copyright (c) 2026 KRM Tech Software -->
<script lang="ts">
	import { onMount } from 'svelte';

	interface Props {
		isMaximized: boolean;
	}

	let { isMaximized }: Props = $props();

	let appWindow: import('@tauri-apps/api/window').Window | null = null;

	onMount(async () => {
		try {
			const { getCurrentWindow } = await import('@tauri-apps/api/window');
			appWindow = getCurrentWindow();
		} catch {
			// Running in browser preview without Tauri
		}
	});

	async function handleDragMouseDown(e: MouseEvent) {
		if (e.button !== 0) return;
		if (e.detail === 2) {
			await appWindow?.toggleMaximize();
			return;
		}
		await appWindow?.startDragging();
	}

	async function handleMinimize() {
		await appWindow?.minimize();
	}

	async function handleToggleMaximize() {
		await appWindow?.toggleMaximize();
	}

	async function handleClose() {
		await appWindow?.close();
	}
</script>

<!-- Slim 24px custom frameless titlebar matching reference screenshots -->
<header
	class="relative z-40 flex h-[24px] w-full shrink-0 items-center justify-end select-none"
	style="background-color: var(--win-titlebar-bg);"
>
	<!-- Full-width drag surface with centered SuZapret label -->
	<div
		role="presentation"
		data-tauri-drag-region
		onmousedown={handleDragMouseDown}
		class="absolute inset-0 flex items-center justify-center"
	>
		<span
			data-tauri-drag-region
			class="pointer-events-none text-[11px] leading-none font-medium tracking-wide"
			style="color: var(--win-titlebar-fg);"
		>
			SuZapret
		</span>
	</div>

	<!-- Compact window controls (35x24px each, matching reference geometry) -->
	<div class="z-10 flex h-full items-stretch">
		<!-- Minimize -->
		<button
			type="button"
			onclick={handleMinimize}
			aria-label="Свернуть"
			title="Свернуть"
			class="flex h-full w-[35px] items-center justify-center text-zinc-500 transition-colors hover:bg-black/[0.06] hover:text-zinc-900 dark:text-[#6e6e76] dark:hover:bg-white/[0.07] dark:hover:text-zinc-200"
		>
			<svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
				<line
					x1="0.75"
					y1="8.75"
					x2="9.25"
					y2="8.75"
					stroke="currentColor"
					stroke-width="1.2"
					stroke-linecap="round"
				/>
			</svg>
		</button>

		<!-- Maximize / Restore -->
		<button
			type="button"
			onclick={handleToggleMaximize}
			aria-label={isMaximized ? 'Восстановить' : 'Развернуть'}
			title={isMaximized ? 'Восстановить' : 'Развернуть'}
			class="flex h-full w-[35px] items-center justify-center text-zinc-500 transition-colors hover:bg-black/[0.06] hover:text-zinc-900 dark:text-[#6e6e76] dark:hover:bg-white/[0.07] dark:hover:text-zinc-200"
		>
			{#if isMaximized}
				<svg width="11" height="10" viewBox="0 0 11 10" fill="none" aria-hidden="true">
					<rect
						x="1.25"
						y="2.75"
						width="6.5"
						height="6"
						rx="1.1"
						stroke="currentColor"
						stroke-width="1.15"
					/>
					<path
						d="M3.25 2.75V2.1C3.25 1.5 3.75 1 4.35 1H8.65C9.25 1 9.75 1.5 9.75 2.1V5.9C9.75 6.5 9.25 7 8.65 7H7.75"
						stroke="currentColor"
						stroke-width="1.15"
						stroke-linecap="round"
					/>
				</svg>
			{:else}
				<svg width="11" height="10" viewBox="0 0 11 10" fill="none" aria-hidden="true">
					<rect
						x="0.85"
						y="0.85"
						width="9.3"
						height="8.3"
						rx="1.5"
						stroke="currentColor"
						stroke-width="1.2"
					/>
				</svg>
			{/if}
		</button>

		<!-- Close -->
		<button
			type="button"
			onclick={handleClose}
			aria-label="Закрыть в трей"
			title="Закрыть в трей"
			class="flex h-full w-[35px] items-center justify-center text-zinc-500 transition-colors hover:bg-[#e53935] hover:text-white dark:text-[#6e6e76] dark:hover:bg-[#e53935] dark:hover:text-white"
		>
			<svg width="10" height="10" viewBox="0 0 10 10" fill="none" aria-hidden="true">
				<path
					d="M1.4 1.4L8.6 8.6M8.6 1.4L1.4 8.6"
					stroke="currentColor"
					stroke-width="1.2"
					stroke-linecap="round"
				/>
			</svg>
		</button>
	</div>
</header>
