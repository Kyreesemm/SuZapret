<!-- Copyright (c) 2026 KRM Tech Software -->
<script lang="ts">
	import { onMount } from 'svelte';
	import '../app.css';
	import Titlebar from '$lib/components/Titlebar.svelte';

	let { children } = $props();

	let isMaximized = $state(false);
	let appWindow: import('@tauri-apps/api/window').Window | null = null;

	type ResizeDir =
		| 'North'
		| 'South'
		| 'East'
		| 'West'
		| 'NorthEast'
		| 'NorthWest'
		| 'SouthEast'
		| 'SouthWest';

	async function startResize(direction: ResizeDir) {
		if (isMaximized) return;
		await appWindow?.startResizeDragging(direction);
	}

	onMount(() => {
		document.documentElement.classList.add('dark');

		let unlistenResize: (() => void) | null = null;

		(async () => {
			try {
				const { getCurrentWindow } = await import('@tauri-apps/api/window');
				appWindow = getCurrentWindow();
				isMaximized = await appWindow.isMaximized();
				unlistenResize = await appWindow.onResized(async () => {
					if (appWindow) {
						isMaximized = await appWindow.isMaximized();
					}
				});
			} catch {
				// Running outside Tauri
			}
		})();

		return () => {
			unlistenResize?.();
		};
	});
</script>

<!-- Custom rounded frameless window shell -->
<div
	class="relative flex h-screen w-screen flex-col overflow-hidden {isMaximized
		? 'rounded-none border-0'
		: 'rounded-[10px] border'}"
	style="background-color: var(--win-body-bg); color: var(--win-fg); border-color: var(--win-border);"
>
	<Titlebar {isMaximized} />

	<div class="relative min-h-0 flex-1 overflow-hidden">
		{@render children()}
	</div>

	<!-- Invisible resize handles for frameless window on Linux & Windows -->
	{#if !isMaximized}
		<div
			role="presentation"
			onmousedown={() => startResize('North')}
			class="fixed top-0 right-2 left-2 z-50 h-[3px] cursor-ns-resize"
		></div>
		<div
			role="presentation"
			onmousedown={() => startResize('South')}
			class="fixed right-2 bottom-0 left-2 z-50 h-[4px] cursor-ns-resize"
		></div>
		<div
			role="presentation"
			onmousedown={() => startResize('West')}
			class="fixed top-2 bottom-2 left-0 z-50 w-[4px] cursor-ew-resize"
		></div>
		<div
			role="presentation"
			onmousedown={() => startResize('East')}
			class="fixed top-2 right-0 bottom-2 z-50 w-[4px] cursor-ew-resize"
		></div>
		<div
			role="presentation"
			onmousedown={() => startResize('NorthWest')}
			class="fixed top-0 left-0 z-50 h-[7px] w-[7px] cursor-nwse-resize"
		></div>
		<div
			role="presentation"
			onmousedown={() => startResize('NorthEast')}
			class="fixed top-0 right-0 z-50 h-[7px] w-[7px] cursor-nesw-resize"
		></div>
		<div
			role="presentation"
			onmousedown={() => startResize('SouthWest')}
			class="fixed bottom-0 left-0 z-50 h-[7px] w-[7px] cursor-nesw-resize"
		></div>
		<div
			role="presentation"
			onmousedown={() => startResize('SouthEast')}
			class="fixed right-0 bottom-0 z-50 h-[7px] w-[7px] cursor-nwse-resize"
		></div>
	{/if}
</div>
