<!-- Copyright (c) 2026 KRM Tech Software -->
<script lang="ts">
	import { onMount, onDestroy } from 'svelte';
	import {
		Activity,
		CheckCircle2,
		Cpu,
		Download,
		FileCode2,
		KeyRound,
		Layers,
		ListFilter,
		Minimize2,
		Pencil,
		Play,
		Power,
		RefreshCw,
		Search,
		Settings,
		Shield,
		ShieldAlert,
		ShieldCheck,
		Sparkles,
		Terminal,
		Wrench,
		X
	} from 'lucide-svelte';
	import { api } from '$lib/api';
	import type {
		AppConfig,
		AutotuneProgress,
		AutotuneReport,
		DoctorReport,
		DryRunPlan,
		Engine,
		FakeBlobInfo,
		GameFilterMode,
		IpsetMode,
		ListFileInfo,
		RunnerStatus,
		StrategyEntry,
		YoutubeWsMode
	} from '$lib/types';

	type Tab = 'dashboard' | 'strategies' | 'autotune' | 'lists' | 'doctor' | 'settings';

	let activeTab = $state<Tab>('dashboard');
	let status = $state<RunnerStatus | null>(null);
	let config = $state<AppConfig | null>(null);
	let strategies = $state<StrategyEntry[]>([]);
	let interfaces = $state<string[]>(['any']);
	let doctorReport = $state<DoctorReport | null>(null);
	let listFiles = $state<ListFileInfo[]>([]);
	let selectedListName = $state<string>('list-general-user.txt');
	let listEditorText = $state<string>('');
	let fakeBlobs = $state<FakeBlobInfo[]>([]);
	let listsSubTab = $state<'lists' | 'fakes'>('lists');
	let logs = $state<string[]>([]);

	// UI state
	let busyAction = $state<string | null>(null);
	let toast = $state<{ kind: 'ok' | 'err'; text: string } | null>(null);
	let searchQuery = $state('');
	let categoryFilter = $state<string>('all');

	// Strategy inspect & rename modals
	let inspectPlan = $state<DryRunPlan | null>(null);
	let renameTarget = $state<StrategyEntry | null>(null);
	let renameName = $state('');
	let renameShort = $state('');
	let renameDesc = $state('');

	// Autotune state
	let autotuneRunning = $state(false);
	let autotuneProgress = $state<AutotuneProgress | null>(null);
	let autotuneReport = $state<AutotuneReport | null>(null);
	let autotuneCustomUrls = $state('');
	let autotuneStopPerfect = $state(false);
	let autotuneApplyBest = $state(true);
	let autotuneTimeoutMs = $state(4000);

	let unlistenProgress: (() => void) | null = null;
	let unlistenStatus: (() => void) | null = null;

	function notify(kind: 'ok' | 'err', text: string) {
		toast = { kind, text };
		setTimeout(() => {
			if (toast?.text === text) toast = null;
		}, 4500);
	}

	async function refreshCore() {
		try {
			const [st, cfg, strats, ifaces] = await Promise.all([
				api.getStatus(),
				api.getConfig(),
				api.listStrategies(),
				api.listInterfaces()
			]);
			status = st;
			config = cfg;
			strategies = strats;
			interfaces = ifaces;
		} catch (e) {
			notify('err', String(e));
		}
	}

	async function loadDoctor() {
		try {
			doctorReport = await api.runDoctor();
		} catch (e) {
			notify('err', String(e));
		}
	}

	async function loadListsAndFakes() {
		try {
			const [ls, fs] = await Promise.all([api.listLists(), api.listFakes()]);
			listFiles = ls;
			fakeBlobs = fs;
			const cur = ls.find((l) => l.name === selectedListName) ?? ls[0];
			if (cur) {
				selectedListName = cur.name;
				listEditorText = cur.content;
			}
		} catch (e) {
			notify('err', String(e));
		}
	}

	async function loadLogs() {
		try {
			logs = await api.tailLogs(150);
		} catch (e) {
			notify('err', String(e));
		}
	}

	onMount(async () => {
		await refreshCore();
		try {
			unlistenProgress = await api.onAutotuneProgress((p) => {
				autotuneProgress = p;
			});
			unlistenStatus = await api.onStatusChanged(() => {
				refreshCore();
			});
		} catch {
			// Running in browser dev mode without Tauri IPC
		}
	});

	onDestroy(() => {
		unlistenProgress?.();
		unlistenStatus?.();
	});

	let activeStrategyObj = $derived(
		strategies.find((s) => s.id === config?.active_strategy) ?? strategies[0] ?? null
	);

	let filteredStrategies = $derived(
		strategies.filter((s) => {
			if (categoryFilter === 'recommended' && !s.recommended) return false;
			if (categoryFilter === 'v1' && s.engine !== 'zapret1') return false;
			if (
				categoryFilter !== 'all' &&
				categoryFilter !== 'recommended' &&
				categoryFilter !== 'v1' &&
				s.category !== categoryFilter
			) {
				return false;
			}
			const q = searchQuery.trim().toLowerCase();
			if (!q) return true;
			return (
				s.name.toLowerCase().includes(q) ||
				s.file.toLowerCase().includes(q) ||
				s.id.toLowerCase().includes(q) ||
				s.description.toLowerCase().includes(q) ||
				s.tags.some((t) => t.toLowerCase().includes(q))
			);
		})
	);

	let selectedListInfo = $derived(listFiles.find((l) => l.name === selectedListName) ?? null);

	async function togglePower() {
		if (!status) return;
		busyAction = 'power';
		try {
			if (status.running) {
				await api.stopZapret();
				notify('ok', 'Обход остановлен, правила файрвола очищены');
			} else {
				const st = await api.startZapret(config?.active_strategy);
				notify('ok', `Запущена стратегия «${st.strategy_name}» (PID ${st.pid})`);
			}
			await refreshCore();
		} catch (e) {
			notify('err', String(e));
		} finally {
			busyAction = null;
		}
	}

	async function selectAndStartStrategy(id: string, autoStart = false) {
		if (!config) return;
		busyAction = `strat:${id}`;
		try {
			config.active_strategy = id;
			config = await api.saveConfig(config);
			if (autoStart || status?.running) {
				const st = await api.startZapret(id);
				notify('ok', `Применена и запущена: ${st.strategy_name}`);
			} else {
				notify('ok', 'Активная стратегия обновлена');
			}
			await refreshCore();
		} catch (e) {
			notify('err', String(e));
		} finally {
			busyAction = null;
		}
	}

	async function openInspect(id: string) {
		try {
			inspectPlan = await api.inspectStrategy(id);
		} catch (e) {
			notify('err', String(e));
		}
	}

	function openRename(entry: StrategyEntry) {
		renameTarget = entry;
		renameName = entry.name;
		renameShort = entry.short_name;
		renameDesc = entry.description;
	}

	async function submitRename() {
		if (!renameTarget) return;
		try {
			await api.renameStrategy(renameTarget.id, renameName, renameShort, renameDesc);
			notify('ok', 'Название стратегии обновлено в strategies.json');
			renameTarget = null;
			await refreshCore();
		} catch (e) {
			notify('err', String(e));
		}
	}

	async function updateGameFilter(mode: GameFilterMode) {
		if (!config) return;
		config.game_filter.mode = mode;
		try {
			config = await api.saveConfig(config);
			notify('ok', 'GameFilter обновлён (перезапустите обход для применения)');
		} catch (e) {
			notify('err', String(e));
		}
	}

	async function updateYoutubeWs(mode: YoutubeWsMode) {
		if (!config) return;
		config.youtube_ws = mode;
		try {
			config = await api.saveConfig(config);
			notify('ok', `YouTube WS: ${mode}`);
		} catch (e) {
			notify('err', String(e));
		}
	}

	async function updateIpset(mode: IpsetMode) {
		try {
			const applied = await api.setIpsetMode(mode);
			if (config) config.ipset_mode = applied;
			notify('ok', `Режим IPSet: ${applied}`);
		} catch (e) {
			notify('err', String(e));
		}
	}

	async function startAutotune() {
		autotuneRunning = true;
		autotuneProgress = null;
		autotuneReport = null;
		try {
			const custom_urls = autotuneCustomUrls
				.split(/[\s,]+/)
				.map((s) => s.trim())
				.filter(Boolean);
			const report = await api.runAutotune({
				strategy_ids: [],
				custom_urls,
				timeout_ms: autotuneTimeoutMs,
				warmup_ms: 1200,
				stop_on_first_perfect: autotuneStopPerfect,
				concurrency: 8,
				apply_best: autotuneApplyBest
			});
			autotuneReport = report;
			if (report.best_strategy_name) {
				notify('ok', `Лучшая стратегия: ${report.best_strategy_name}`);
			} else {
				notify('err', 'Рабочая стратегия не найдена');
			}
			await refreshCore();
		} catch (e) {
			notify('err', String(e));
		} finally {
			autotuneRunning = false;
		}
	}

	async function saveCurrentList() {
		if (!selectedListInfo?.editable) return;
		try {
			await api.saveList(selectedListInfo.name, listEditorText);
			notify('ok', `Список ${selectedListInfo.name} сохранён`);
			await loadListsAndFakes();
		} catch (e) {
			notify('err', String(e));
		}
	}

	async function applyFake(slot: 'discord_udp' | 'game_udp', file: string) {
		try {
			await api.setActiveFake(slot, file);
			notify('ok', `Активный фейк обновлён: ${file}`);
			await loadListsAndFakes();
		} catch (e) {
			notify('err', String(e));
		}
	}

	async function downloadCore(engine: Engine) {
		busyAction = `dl:${engine}`;
		try {
			await api.downloadBinaries(engine);
			notify('ok', `Ядро ${engine} успешно загружено и проверено по SHA-256`);
			await refreshCore();
			await loadDoctor();
		} catch (e) {
			notify('err', String(e));
		} finally {
			busyAction = null;
		}
	}

	async function syncFlowseal() {
		busyAction = 'sync';
		try {
			const rep = await api.syncAssets();
			notify(
				'ok',
				`Flowseal ${rep.version}: ${rep.strategies_updated} стратегий, ${rep.lua_updated} Lua, ${rep.blobs_updated} фейков`
			);
			await refreshCore();
		} catch (e) {
			notify('err', String(e));
		} finally {
			busyAction = null;
		}
	}

	async function saveSettings() {
		if (!config) return;
		try {
			config = await api.saveConfig(config);
			notify('ok', 'Настройки сохранены');
		} catch (e) {
			notify('err', String(e));
		}
	}

	async function handleService(install: boolean) {
		busyAction = 'service';
		try {
			const msg = install ? await api.installService() : await api.removeService();
			notify('ok', msg);
			await refreshCore();
		} catch (e) {
			notify('err', String(e));
		} finally {
			busyAction = null;
		}
	}

	async function handleElevateDaemon() {
		busyAction = 'elevate';
		try {
			const info = await api.elevateDaemon();
			notify('ok', `Ядро запущено с правами root/Admin (PID ${info.pid}) — пароли больше не потребуются`);
			await refreshCore();
		} catch (e) {
			notify('err', String(e));
		} finally {
			busyAction = null;
		}
	}

	async function handleMinimizeToTray() {
		try {
			await api.minimizeToTray();
		} catch (e) {
			notify('err', String(e));
		}
	}

	function switchTab(tab: Tab) {
		activeTab = tab;
		if (tab === 'doctor') loadDoctor();
		if (tab === 'lists') loadListsAndFakes();
		if (tab === 'settings') loadLogs();
	}
</script>

<div class="flex h-full w-full bg-[#f8f8fa] text-zinc-900 select-none dark:bg-[#111113] dark:text-zinc-100">
	<!-- Sidebar -->
	<aside class="flex w-60 shrink-0 flex-col border-r border-black/[0.08] bg-white p-4 dark:border-white/[0.06] dark:bg-[#161619]">
		<div class="mb-6 flex items-center gap-3 px-2">
			<div
				class="flex h-9 w-9 items-center justify-center rounded-xl bg-gradient-to-br from-indigo-500 to-emerald-500 shadow-lg shadow-indigo-500/20"
			>
				<Shield class="h-5 w-5 text-white" />
			</div>
			<div>
				<div class="text-base font-bold tracking-tight">SuZapret</div>
				<div class="flex items-center gap-1.5 text-xs text-zinc-400">
					<span
						class="h-2 w-2 rounded-full {status?.running
							? 'bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.8)]'
							: 'bg-zinc-600'}"
					></span>
					{status?.running ? 'Обход активен' : 'Остановлен'}
				</div>
			</div>
		</div>

		<nav class="flex flex-1 flex-col gap-1">
			{#each [
				{ id: 'dashboard', label: 'Главная', icon: Activity },
				{ id: 'strategies', label: 'Стратегии', icon: Layers },
				{ id: 'autotune', label: 'Автоподбор', icon: Sparkles },
				{ id: 'lists', label: 'Списки и фейки', icon: ListFilter },
				{ id: 'doctor', label: 'Диагностика', icon: Wrench },
				{ id: 'settings', label: 'Настройки и логи', icon: Settings }
			] as item (item.id)}
				<button
					onclick={() => switchTab(item.id as Tab)}
					class="flex items-center gap-3 rounded-xl px-3 py-2.5 text-left text-sm font-medium transition-all {activeTab ===
					item.id
						? 'bg-indigo-500/15 text-indigo-300 ring-1 ring-indigo-500/30'
						: 'text-zinc-400 hover:bg-zinc-800/60 hover:text-zinc-100'}"
				>
					<item.icon class="h-4 w-4 shrink-0" />
					<span>{item.label}</span>
				</button>
			{/each}
		</nav>

		<div class="mt-4 space-y-2">
			{#if status && !status.daemon_privileged}
				<button
					onclick={handleElevateDaemon}
					disabled={busyAction !== null}
					class="flex w-full items-center justify-center gap-2 rounded-xl border border-amber-500/30 bg-amber-500/10 px-3 py-2 text-xs font-semibold text-amber-200 transition hover:bg-amber-500/20 disabled:opacity-50"
				>
					<KeyRound class="h-3.5 w-3.5 shrink-0" />
					{busyAction === 'elevate' ? 'Запуск ядра...' : 'Права ядру (1 раз)'}
				</button>
			{/if}

			<button
				onclick={handleMinimizeToTray}
				class="flex w-full items-center justify-center gap-2 rounded-xl border border-zinc-800 bg-zinc-900/80 px-3 py-2 text-xs font-medium text-zinc-300 transition hover:bg-zinc-800 hover:text-zinc-100"
			>
				<Minimize2 class="h-3.5 w-3.5 shrink-0" />
				Свернуть в трей
			</button>

			<div class="rounded-xl border border-zinc-800/80 bg-zinc-900/80 p-3 text-xs text-zinc-400">
				<div class="flex items-center justify-between">
					<span>Ядро IPC</span>
					<span class={status?.daemon_privileged ? 'text-emerald-400' : 'text-amber-400'}>
						{status?.daemon_connected
							? status.daemon_privileged
								? 'root / Admin'
								: 'User'
							: 'Отключено'}
					</span>
				</div>
				<div class="mt-1.5 flex items-center justify-between">
					<span>Ядро zapret2</span>
					<span class={status?.engine_v2_installed ? 'text-emerald-400' : 'text-amber-400'}>
						{status?.engine_v2_installed ? 'Готово' : 'Не скачано'}
					</span>
				</div>
				<div class="mt-2 border-t border-zinc-800/80 pt-1.5 text-center text-[10px] text-zinc-500">
					© 2026 KRM Tech Software
				</div>
			</div>
		</div>
	</aside>

	<!-- Main Content -->
	<main class="flex-1 overflow-y-auto p-6">
		<!-- DASHBOARD -->
		{#if activeTab === 'dashboard'}
			<div class="mx-auto max-w-4xl space-y-6">
				{#if status && !status.engine_v2_installed}
					<div
						class="flex items-center justify-between gap-4 rounded-2xl border border-amber-500/30 bg-amber-500/10 p-4"
					>
						<div class="flex items-center gap-3">
							<ShieldAlert class="h-5 w-5 shrink-0 text-amber-400" />
							<div class="text-sm">
								<div class="font-semibold text-amber-200">Ядро zapret2 ещё не скачано</div>
								<div class="text-amber-200/75">
									Загрузите официальный бинарник (nfqws2 / winws2 + WinDivert) для запуска стратегий.
								</div>
							</div>
						</div>
						<button
							onclick={() => downloadCore('zapret2')}
							disabled={busyAction !== null}
							class="flex shrink-0 items-center gap-2 rounded-xl bg-amber-500 px-4 py-2 text-sm font-semibold text-zinc-950 transition hover:bg-amber-400 disabled:opacity-50"
						>
							<Download class="h-4 w-4" />
							{busyAction === 'dl:zapret2' ? 'Загрузка...' : 'Скачать ядро'}
						</button>
					</div>
				{/if}

				<!-- Hero Power Card -->
				<div
					class="relative overflow-hidden rounded-3xl border border-zinc-800/80 bg-gradient-to-br from-zinc-900 via-zinc-900 to-zinc-950 p-6 shadow-xl"
				>
					<div class="flex flex-col items-start justify-between gap-6 md:flex-row md:items-center">
						<div class="space-y-2">
							<div class="inline-flex items-center gap-2 rounded-full border border-zinc-800 bg-zinc-950/70 px-3 py-1 text-xs">
								<span
									class="h-2 w-2 rounded-full {status?.running ? 'bg-emerald-400 animate-pulse' : 'bg-zinc-500'}"
								></span>
								<span class="font-medium text-zinc-300">
									{status?.running ? 'Защита от DPI активна' : 'Готов к запуску'}
								</span>
							</div>
							<h1 class="text-2xl font-bold tracking-tight">
								{status?.state?.strategy_name ?? activeStrategyObj?.name ?? 'Выберите стратегию'}
							</h1>
							<p class="max-w-lg text-sm text-zinc-400">
								{activeStrategyObj?.description ?? 'Кроссплатформенный обход DPI на базе zapret2 и стратегий Flowseal.'}
							</p>
							<div class="flex flex-wrap items-center gap-2 pt-1 text-xs">
								<span class="rounded-lg bg-zinc-800/90 px-2.5 py-1 font-mono text-zinc-300">
									{activeStrategyObj?.file ?? '—'}
								</span>
								<span class="rounded-lg bg-indigo-500/15 px-2.5 py-1 font-semibold text-indigo-300">
									{(status?.state?.engine ?? activeStrategyObj?.engine) === 'zapret1'
										? 'zapret v1'
										: 'zapret2'}
								</span>
								{#if status?.state}
									<span class="rounded-lg bg-emerald-500/15 px-2.5 py-1 font-mono text-emerald-300">
										PID {status.state.pid}
									</span>
									{#if status.state.firewall_backend}
										<span class="rounded-lg bg-zinc-800 px-2.5 py-1 text-zinc-300">
											{status.state.firewall_backend}
										</span>
									{/if}
								{/if}
							</div>
						</div>

						<button
							onclick={togglePower}
							disabled={busyAction !== null}
							class="group relative flex h-28 w-28 shrink-0 flex-col items-center justify-center rounded-full border-2 transition-all active:scale-95 disabled:opacity-50 {status?.running
								? 'border-emerald-400/60 bg-emerald-500/15 text-emerald-300 shadow-[0_0_40px_rgba(16,185,129,0.28)] hover:bg-emerald-500/25'
								: 'border-indigo-500/50 bg-indigo-500/15 text-indigo-200 shadow-[0_0_35px_rgba(99,102,241,0.22)] hover:bg-indigo-500/25'}"
						>
							<Power class="h-9 w-9 transition-transform group-hover:scale-110" />
							<span class="mt-1 text-xs font-semibold">
								{busyAction === 'power' ? '...' : status?.running ? 'Стоп' : 'Старт'}
							</span>
						</button>
					</div>

					{#if status?.state}
						<div class="mt-5 grid grid-cols-1 gap-3 border-t border-zinc-800/80 pt-4 text-xs sm:grid-cols-2">
							<div class="rounded-xl bg-zinc-950/60 p-3">
								<div class="text-zinc-500">TCP порты</div>
								<div class="mt-1 font-mono text-zinc-200">
									{status.state.tcp_ports.join(', ') || '—'}
								</div>
							</div>
							<div class="rounded-xl bg-zinc-950/60 p-3">
								<div class="text-zinc-500">UDP порты</div>
								<div class="mt-1 font-mono text-zinc-200">
									{status.state.udp_ports.join(', ') || '—'}
								</div>
							</div>
						</div>
					{/if}
				</div>

				<!-- Quick Controls -->
				{#if config}
					<div class="grid grid-cols-1 gap-4 md:grid-cols-3">
						<!-- GameFilter -->
						<div class="rounded-2xl border border-zinc-800/80 bg-zinc-900/50 p-4">
							<div class="text-sm font-semibold">GameFilter</div>
							<p class="mt-0.5 text-xs text-zinc-400">Обход для игр (порты &gt; 1023)</p>
							<div class="mt-3 grid grid-cols-2 gap-1.5">
								{#each [
									{ id: 'disabled', label: 'Выкл' },
									{ id: 'all', label: 'TCP + UDP' },
									{ id: 'tcp', label: 'TCP' },
									{ id: 'udp', label: 'UDP' }
								] as opt}
									<button
										onclick={() => updateGameFilter(opt.id as GameFilterMode)}
										class="rounded-lg px-2.5 py-1.5 text-xs font-medium transition {config.game_filter
											.mode === opt.id
											? 'bg-indigo-500 text-white'
											: 'bg-zinc-800/70 text-zinc-300 hover:bg-zinc-800'}"
									>
										{opt.label}
									</button>
								{/each}
							</div>
						</div>

						<!-- YouTube WS -->
						<div class="rounded-2xl border border-zinc-800/80 bg-zinc-900/50 p-4">
							<div class="text-sm font-semibold">YouTube WS</div>
							<p class="mt-0.5 text-xs text-zinc-400">Ускорение видео googlevideo</p>
							<div class="mt-3 grid grid-cols-2 gap-1.5">
								{#each [
									{ id: 'disabled', label: 'Выкл' },
									{ id: 'ws-disorder', label: 'Disorder' },
									{ id: 'ws-disorder2', label: 'Disorder 2' },
									{ id: 'ws-fake', label: 'Fake' }
								] as opt}
									<button
										onclick={() => updateYoutubeWs(opt.id as YoutubeWsMode)}
										class="rounded-lg px-2.5 py-1.5 text-xs font-medium transition {config.youtube_ws ===
										opt.id
											? 'bg-indigo-500 text-white'
											: 'bg-zinc-800/70 text-zinc-300 hover:bg-zinc-800'}"
									>
										{opt.label}
									</button>
								{/each}
							</div>
						</div>

						<!-- IPSet Mode -->
						<div class="rounded-2xl border border-zinc-800/80 bg-zinc-900/50 p-4">
							<div class="text-sm font-semibold">IPSet Фильтр</div>
							<p class="mt-0.5 text-xs text-zinc-400">Режим фильтрации по IP</p>
							<div class="mt-3 grid grid-cols-3 gap-1.5">
								{#each [
									{ id: 'loaded', label: 'Loaded' },
									{ id: 'any', label: 'Any' },
									{ id: 'none', label: 'None' }
								] as opt}
									<button
										onclick={() => updateIpset(opt.id as IpsetMode)}
										class="rounded-lg px-2 py-1.5 text-xs font-medium transition {config.ipset_mode ===
										opt.id
											? 'bg-indigo-500 text-white'
											: 'bg-zinc-800/70 text-zinc-300 hover:bg-zinc-800'}"
									>
										{opt.label}
									</button>
								{/each}
							</div>
						</div>
					</div>
				{/if}

				<!-- Quick Actions -->
				<div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
					<button
						onclick={() => switchTab('autotune')}
						class="flex items-center justify-between rounded-2xl border border-zinc-800/80 bg-zinc-900/40 p-4 text-left transition hover:border-indigo-500/40 hover:bg-zinc-900"
					>
						<div>
							<div class="flex items-center gap-2 text-sm font-semibold text-indigo-300">
								<Sparkles class="h-4 w-4" />
								Автоподбор стратегии
							</div>
							<p class="mt-1 text-xs text-zinc-400">
								Автоматически протестирует стратегии на YouTube и Discord и выберет лучшую.
							</p>
						</div>
					</button>

					<button
						onclick={() => switchTab('strategies')}
						class="flex items-center justify-between rounded-2xl border border-zinc-800/80 bg-zinc-900/40 p-4 text-left transition hover:border-emerald-500/40 hover:bg-zinc-900"
					>
						<div>
							<div class="flex items-center gap-2 text-sm font-semibold text-emerald-300">
								<Layers class="h-4 w-4" />
								Каталог стратегий ({strategies.length})
							</div>
							<p class="mt-1 text-xs text-zinc-400">
								Переключение, предпросмотр разобранных флагов и переименование через strategies.json.
							</p>
						</div>
					</button>
				</div>
			</div>

		<!-- STRATEGIES -->
		{:else if activeTab === 'strategies'}
			<div class="mx-auto max-w-5xl space-y-5">
				<div class="flex flex-col justify-between gap-3 sm:flex-row sm:items-center">
					<div>
						<h2 class="text-xl font-bold">Стратегии обхода</h2>
						<p class="text-sm text-zinc-400">
							Управляются через <code class="text-zinc-300">assets/strategies.json</code> + парсер
							<code class="text-zinc-300">.bat</code> на Rust
						</p>
					</div>
					<div class="relative w-full sm:w-72">
						<Search class="pointer-events-none absolute top-2.5 left-3 h-4 w-4 text-zinc-500" />
						<input
							type="text"
							bind:value={searchQuery}
							placeholder="Поиск по названию, файлу, тегу..."
							class="w-full rounded-xl border border-zinc-800 bg-zinc-900 py-2 pr-3 pl-9 text-sm text-zinc-100 placeholder-zinc-500 focus:border-indigo-500 focus:outline-none"
						/>
					</div>
				</div>

				<!-- Category Filter Chips -->
				<div class="flex flex-wrap gap-2">
					{#each [
						{ id: 'all', label: 'Все' },
						{ id: 'recommended', label: '★ Рекомендованные' },
						{ id: 'general', label: 'Базовые' },
						{ id: 'alt', label: 'ALT' },
						{ id: 'fake_tls', label: 'Fake TLS Auto' },
						{ id: 'simple_fake', label: 'Simple Fake' },
						{ id: 'experimental', label: 'EXP' },
						{ id: 'v1', label: 'Legacy v1' }
					] as chip}
						<button
							onclick={() => (categoryFilter = chip.id)}
							class="rounded-xl px-3 py-1.5 text-xs font-medium transition {categoryFilter === chip.id
								? 'bg-indigo-500 text-white'
								: 'bg-zinc-900 text-zinc-400 ring-1 ring-zinc-800 hover:text-zinc-200'}"
						>
							{chip.label}
						</button>
					{/each}
				</div>

				<!-- Cards Grid -->
				<div class="grid grid-cols-1 gap-3 md:grid-cols-2">
					{#each filteredStrategies as strat (strat.id)}
						<div
							class="flex flex-col justify-between rounded-2xl border p-4 transition {config?.active_strategy ===
							strat.id
								? 'border-indigo-500/60 bg-indigo-500/10'
								: 'border-zinc-800/80 bg-zinc-900/50 hover:border-zinc-700'}"
						>
							<div>
								<div class="flex items-start justify-between gap-2">
									<div>
										<div class="flex items-center gap-2">
											<span class="font-semibold text-zinc-100">{strat.name}</span>
											{#if strat.recommended}
												<span class="rounded-md bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
													★ TOP
												</span>
											{/if}
										</div>
										<div class="mt-0.5 font-mono text-xs text-zinc-500">{strat.file}</div>
									</div>
									<span
										class="rounded-lg px-2 py-0.5 text-[11px] font-semibold {strat.engine === 'zapret2'
											? 'bg-cyan-500/15 text-cyan-300'
											: 'bg-fuchsia-500/15 text-fuchsia-300'}"
									>
										{strat.engine === 'zapret2' ? 'v2' : 'v1'}
									</span>
								</div>
								<p class="mt-2 text-xs leading-relaxed text-zinc-400">{strat.description}</p>
								<div class="mt-3 flex flex-wrap gap-1.5">
									{#each strat.tags as tag}
										<span class="rounded-md bg-zinc-800/90 px-2 py-0.5 text-[11px] text-zinc-300">
											{tag}
										</span>
									{/each}
								</div>
							</div>

							<div class="mt-4 flex items-center gap-2 border-t border-zinc-800/70 pt-3">
								<button
									onclick={() => selectAndStartStrategy(strat.id, true)}
									disabled={busyAction !== null}
									class="flex flex-1 items-center justify-center gap-1.5 rounded-xl px-3 py-1.5 text-xs font-semibold transition {config?.active_strategy ===
										strat.id && status?.running
										? 'bg-emerald-500/20 text-emerald-300'
										: 'bg-indigo-500 text-white hover:bg-indigo-400'}"
								>
									<Play class="h-3.5 w-3.5" />
									{config?.active_strategy === strat.id && status?.running ? 'Активна' : 'Запустить'}
								</button>
								<button
									onclick={() => openInspect(strat.id)}
									title="Предпросмотр парсера (.bat → argv)"
									class="rounded-xl bg-zinc-800/90 p-2 text-zinc-300 transition hover:bg-zinc-700"
								>
									<FileCode2 class="h-3.5 w-3.5" />
								</button>
								<button
									onclick={() => openRename(strat)}
									title="Переименовать в strategies.json"
									class="rounded-xl bg-zinc-800/90 p-2 text-zinc-300 transition hover:bg-zinc-700"
								>
									<Pencil class="h-3.5 w-3.5" />
								</button>
							</div>
						</div>
					{/each}
				</div>
			</div>

		<!-- AUTOTUNE -->
		{:else if activeTab === 'autotune'}
			<div class="mx-auto max-w-4xl space-y-5">
				<div>
					<h2 class="text-xl font-bold">Автоматический подбор стратегий</h2>
					<p class="text-sm text-zinc-400">
						Последовательно тестирует стратегии на доступность Discord, YouTube и ваших доменов,
						ранжируя их по успешности и задержке.
					</p>
				</div>

				<div class="space-y-4 rounded-2xl border border-zinc-800/80 bg-zinc-900/50 p-5">
					<div>
						<label class="block text-xs font-medium text-zinc-400" for="custom-urls">
							Свои домены/URL (оставьте пустым для стандартного набора из targets.txt)
						</label>
						<input
							id="custom-urls"
							type="text"
							bind:value={autotuneCustomUrls}
							placeholder="Например: https://www.youtube.com, https://discord.com"
							class="mt-1.5 w-full rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-2 text-sm text-zinc-100 placeholder-zinc-600 focus:border-indigo-500 focus:outline-none"
						/>
					</div>

					<div class="flex flex-wrap items-center gap-6 text-sm">
						<label class="flex items-center gap-2 text-zinc-300">
							<input type="checkbox" bind:checked={autotuneApplyBest} class="rounded accent-indigo-500" />
							Автоматически применить лучшую
						</label>
						<label class="flex items-center gap-2 text-zinc-300">
							<input type="checkbox" bind:checked={autotuneStopPerfect} class="rounded accent-indigo-500" />
							Остановиться при 100% успехе
						</label>
						<label class="flex items-center gap-2 text-zinc-300">
							<span>Таймаут (мс):</span>
							<input
								type="number"
								bind:value={autotuneTimeoutMs}
								min={1000}
								max={15000}
								step={500}
								class="w-24 rounded-lg border border-zinc-800 bg-zinc-950 px-2 py-1 text-xs"
							/>
						</label>
					</div>

					<button
						onclick={startAutotune}
						disabled={autotuneRunning}
						class="flex items-center gap-2 rounded-xl bg-indigo-500 px-5 py-2.5 text-sm font-semibold text-white transition hover:bg-indigo-400 disabled:opacity-50"
					>
						<Sparkles class="h-4 w-4" />
						{autotuneRunning ? 'Идёт подбор стратегий...' : 'Запустить автоподбор'}
					</button>

					{#if autotuneRunning && autotuneProgress}
						<div class="space-y-2 pt-2">
							<div class="flex justify-between text-xs text-zinc-400">
								<span>
									Проверка [{autotuneProgress.current_index}/{autotuneProgress.total_strategies}]:
									<strong class="text-zinc-200">{autotuneProgress.strategy_name}</strong>
								</span>
								<span>
									{Math.round(
										(autotuneProgress.current_index / Math.max(1, autotuneProgress.total_strategies)) *
											100
									)}%
								</span>
							</div>
							<div class="h-2 w-full overflow-hidden rounded-full bg-zinc-800">
								<div
									class="h-full bg-gradient-to-r from-indigo-500 to-emerald-400 transition-all duration-300"
									style="width: {(autotuneProgress.current_index /
										Math.max(1, autotuneProgress.total_strategies)) *
										100}%"
								></div>
							</div>
						</div>
					{/if}
				</div>

				{#if autotuneReport}
					<div class="space-y-3 rounded-2xl border border-zinc-800/80 bg-zinc-900/50 p-5">
						<div class="flex items-center justify-between">
							<div>
								<h3 class="font-semibold">Результаты тестирования</h3>
								<p class="text-xs text-zinc-400">
									Проверено стратегий: {autotuneReport.tested_count}, целей: {autotuneReport.target_count},
									время: {(autotuneReport.duration_ms / 1000).toFixed(1)} с
								</p>
							</div>
							{#if autotuneReport.best_strategy_name}
								<span class="rounded-xl bg-emerald-500/15 px-3 py-1.5 text-xs font-semibold text-emerald-300">
									★ Лучшая: {autotuneReport.best_strategy_name}
								</span>
							{/if}
						</div>

						<div class="divide-y divide-zinc-800/70">
							{#each autotuneReport.results as res, i}
								<div class="flex items-center justify-between gap-4 py-3 text-sm">
									<div class="min-w-0 flex-1">
										<div class="flex items-center gap-2">
											<span class="font-mono text-xs text-zinc-500">#{i + 1}</span>
											<span class="truncate font-medium text-zinc-100">{res.strategy_name}</span>
										</div>
										{#if res.start_error}
											<div class="mt-0.5 text-xs text-rose-400">{res.start_error}</div>
										{/if}
									</div>
									<div class="flex items-center gap-4 text-xs">
										<span
											class="font-semibold {res.success_rate >= 80
												? 'text-emerald-400'
												: res.success_rate >= 40
													? 'text-amber-300'
													: 'text-rose-400'}"
										>
											{res.passed_count}/{res.total_count} ({Math.round(res.success_rate)}%)
										</span>
										<span class="w-16 text-right font-mono text-zinc-400">
											{res.avg_latency_ms} мс
										</span>
										<button
											onclick={() => selectAndStartStrategy(res.strategy_id, true)}
											class="rounded-lg bg-zinc-800 px-3 py-1 font-medium text-zinc-200 hover:bg-indigo-500 hover:text-white"
										>
											Применить
										</button>
									</div>
								</div>
							{/each}
						</div>
					</div>
				{/if}
			</div>

		<!-- LISTS & FAKES -->
		{:else if activeTab === 'lists'}
			<div class="mx-auto max-w-5xl space-y-5">
				<div class="flex items-center justify-between">
					<div>
						<h2 class="text-xl font-bold">Списки доменов, IPSet и фейк-пакеты</h2>
						<p class="text-sm text-zinc-400">
							Редактируйте пользовательские списки и меняйте активные UDP-фейки без консоли.
						</p>
					</div>
					<div class="flex gap-2 rounded-xl bg-zinc-900 p-1 ring-1 ring-zinc-800">
						<button
							onclick={() => (listsSubTab = 'lists')}
							class="rounded-lg px-3 py-1.5 text-xs font-medium {listsSubTab === 'lists'
								? 'bg-indigo-500 text-white'
								: 'text-zinc-400'}"
						>
							Списки ({listFiles.length})
						</button>
						<button
							onclick={() => (listsSubTab = 'fakes')}
							class="rounded-lg px-3 py-1.5 text-xs font-medium {listsSubTab === 'fakes'
								? 'bg-indigo-500 text-white'
								: 'text-zinc-400'}"
						>
							Фейки .bin ({fakeBlobs.length})
						</button>
					</div>
				</div>

				{#if listsSubTab === 'lists'}
					<div class="grid grid-cols-1 gap-4 md:grid-cols-3">
						<div class="space-y-1.5">
							{#each listFiles as item}
								<button
									onclick={() => {
										selectedListName = item.name;
										listEditorText = item.content;
									}}
									class="flex w-full items-center justify-between rounded-xl border px-3 py-2.5 text-left text-xs transition {selectedListName ===
									item.name
										? 'border-indigo-500/60 bg-indigo-500/15 text-indigo-200'
										: 'border-zinc-800/80 bg-zinc-900/50 text-zinc-300 hover:bg-zinc-900'}"
								>
									<div class="truncate">
										<div class="font-mono font-medium">{item.name}</div>
										<div class="text-[11px] text-zinc-500">{item.entry_count} записей</div>
									</div>
									<span
										class="rounded px-1.5 py-0.5 text-[10px] font-semibold {item.editable
											? 'bg-emerald-500/15 text-emerald-300'
											: 'bg-zinc-800 text-zinc-500'}"
									>
										{item.editable ? 'RW' : 'RO'}
									</span>
								</button>
							{/each}
						</div>

						<div class="flex flex-col rounded-2xl border border-zinc-800/80 bg-zinc-900/50 p-4 md:col-span-2">
							{#if selectedListInfo}
								<div class="mb-3 flex items-center justify-between">
									<div>
										<div class="font-mono text-sm font-semibold">{selectedListInfo.name}</div>
										<div class="text-xs text-zinc-400">{selectedListInfo.description}</div>
									</div>
									{#if selectedListInfo.editable}
										<button
											onclick={saveCurrentList}
											class="rounded-xl bg-indigo-500 px-4 py-1.5 text-xs font-semibold text-white hover:bg-indigo-400"
										>
											Сохранить
										</button>
									{/if}
								</div>
								<textarea
									bind:value={listEditorText}
									readonly={!selectedListInfo.editable}
									rows={18}
									class="w-full flex-1 resize-none rounded-xl border border-zinc-800 bg-zinc-950 p-3 font-mono text-xs text-zinc-200 focus:border-indigo-500 focus:outline-none"
								></textarea>
							{/if}
						</div>
					</div>
				{:else}
					<div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
						{#each fakeBlobs as blob}
							<div
								class="flex items-center justify-between rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-3.5"
							>
								<div class="min-w-0">
									<div class="flex items-center gap-2">
										<span class="truncate font-mono text-xs font-medium text-zinc-200">
											{blob.file}
										</span>
										{#if blob.is_active_discord}
											<span class="rounded bg-indigo-500/20 px-1.5 py-0.5 text-[10px] font-semibold text-indigo-300">
												DISCORD
											</span>
										{/if}
										{#if blob.is_active_game}
											<span class="rounded bg-amber-500/20 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
												GAME
											</span>
										{/if}
									</div>
									<div class="mt-0.5 text-[11px] text-zinc-500">{blob.size_bytes} байт</div>
								</div>
								<div class="flex shrink-0 gap-1.5">
									<button
										onclick={() => applyFake('discord_udp', blob.file)}
										class="rounded-lg bg-zinc-800 px-2.5 py-1 text-[11px] text-zinc-300 hover:bg-indigo-500 hover:text-white"
									>
										Discord
									</button>
									<button
										onclick={() => applyFake('game_udp', blob.file)}
										class="rounded-lg bg-zinc-800 px-2.5 py-1 text-[11px] text-zinc-300 hover:bg-amber-500 hover:text-zinc-950"
									>
										Игры
									</button>
								</div>
							</div>
						{/each}
					</div>
				{/if}
			</div>

		<!-- DOCTOR & UPDATES -->
		{:else if activeTab === 'doctor'}
			<div class="mx-auto max-w-4xl space-y-5">
				<div class="flex items-center justify-between">
					<div>
						<h2 class="text-xl font-bold">Диагностика и обновления</h2>
						<p class="text-sm text-zinc-400">
							Проверка системы, установка бинарников ядра и синхронизация стратегий Flowseal.
						</p>
					</div>
					<button
						onclick={loadDoctor}
						class="flex items-center gap-2 rounded-xl bg-zinc-800 px-3.5 py-2 text-xs font-semibold hover:bg-zinc-700"
					>
						<RefreshCw class="h-3.5 w-3.5" />
						Перепроверить
					</button>
				</div>

				<!-- Download / Sync Controls -->
				<div class="grid grid-cols-1 gap-3 sm:grid-cols-3">
					<button
						onclick={() => downloadCore('zapret2')}
						disabled={busyAction !== null}
						class="flex flex-col items-start rounded-2xl border border-indigo-500/30 bg-indigo-500/10 p-4 text-left transition hover:bg-indigo-500/15 disabled:opacity-50"
					>
						<div class="flex items-center gap-2 text-sm font-semibold text-indigo-300">
							<Download class="h-4 w-4" />
							{busyAction === 'dl:zapret2' ? 'Загрузка...' : 'Ядро zapret2'}
						</div>
						<p class="mt-1 text-xs text-zinc-400">
							Скачать официальный nfqws2 / winws2 + WinDivert (основное ядро)
						</p>
					</button>

					<button
						onclick={() => downloadCore('zapret1')}
						disabled={busyAction !== null}
						class="flex flex-col items-start rounded-2xl border border-zinc-800 bg-zinc-900/50 p-4 text-left transition hover:border-zinc-700 disabled:opacity-50"
					>
						<div class="flex items-center gap-2 text-sm font-semibold text-zinc-200">
							<Cpu class="h-4 w-4" />
							{busyAction === 'dl:zapret1' ? 'Загрузка...' : 'Ядро zapret v1'}
						</div>
						<p class="mt-1 text-xs text-zinc-400">
							Опционально: nfqws / winws для legacy v1-стратегий
						</p>
					</button>

					<button
						onclick={syncFlowseal}
						disabled={busyAction !== null}
						class="flex flex-col items-start rounded-2xl border border-emerald-500/30 bg-emerald-500/10 p-4 text-left transition hover:bg-emerald-500/15 disabled:opacity-50"
					>
						<div class="flex items-center gap-2 text-sm font-semibold text-emerald-300">
							<RefreshCw class="h-4 w-4" />
							{busyAction === 'sync' ? 'Синхронизация...' : 'Обновить Flowseal'}
						</div>
						<p class="mt-1 text-xs text-zinc-400">
							Подтянуть свежие .bat стратегии, Lua, фейки и списки (без сброса user-списков)
						</p>
					</button>
				</div>

				{#if doctorReport}
					<div class="space-y-2.5">
						{#each doctorReport.items as item}
							<div
								class="flex items-start gap-3 rounded-2xl border p-4 {item.severity === 'ok'
									? 'border-zinc-800/80 bg-zinc-900/40'
									: item.severity === 'warning'
										? 'border-amber-500/30 bg-amber-500/5'
										: 'border-rose-500/40 bg-rose-500/10'}"
							>
								{#if item.severity === 'ok'}
									<CheckCircle2 class="mt-0.5 h-5 w-5 shrink-0 text-emerald-400" />
								{:else if item.severity === 'warning'}
									<ShieldAlert class="mt-0.5 h-5 w-5 shrink-0 text-amber-400" />
								{:else}
									<ShieldAlert class="mt-0.5 h-5 w-5 shrink-0 text-rose-400" />
								{/if}
								<div class="text-sm">
									<div class="font-semibold text-zinc-100">{item.title}</div>
									<div class="mt-0.5 text-zinc-300">{item.message}</div>
									{#if item.hint}
										<div class="mt-1 text-xs text-zinc-400">→ {item.hint}</div>
									{/if}
								</div>
							</div>
						{/each}
					</div>
				{/if}
			</div>

		<!-- SETTINGS & LOGS -->
		{:else if activeTab === 'settings'}
			<div class="mx-auto max-w-4xl space-y-5">
				<h2 class="text-xl font-bold">Настройки, автозапуск и логи</h2>

				{#if config}
					<div class="grid grid-cols-1 gap-4 md:grid-cols-2">
						<!-- Linux / Network Settings -->
						<div class="space-y-3 rounded-2xl border border-zinc-800/80 bg-zinc-900/50 p-5">
							<h3 class="text-sm font-semibold">Сетевые параметры (Linux NFQUEUE)</h3>
							<div>
								<label class="text-xs text-zinc-400" for="iface">Сетевой интерфейс</label>
								<select
									id="iface"
									bind:value={config.linux.interface}
									class="mt-1 w-full rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-2 text-sm"
								>
									{#each interfaces as iface}
										<option value={iface}>{iface}</option>
									{/each}
								</select>
							</div>
							<div class="grid grid-cols-2 gap-3">
								<div>
									<label class="text-xs text-zinc-400" for="fw">Файрвол</label>
									<select
										id="fw"
										bind:value={config.linux.firewall_backend}
										class="mt-1 w-full rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-2 text-sm"
									>
										<option value="auto">Auto</option>
										<option value="nftables">nftables</option>
										<option value="iptables">iptables</option>
									</select>
								</div>
								<div>
									<label class="text-xs text-zinc-400" for="qnum">NFQUEUE #</label>
									<input
										id="qnum"
										type="number"
										bind:value={config.linux.queue_num}
										class="mt-1 w-full rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-2 text-sm"
									/>
								</div>
							</div>
							<div class="grid grid-cols-2 gap-3">
								<div>
									<label class="text-xs text-zinc-400" for="gftcp">GameFilter TCP порты</label>
									<input
										id="gftcp"
										type="text"
										bind:value={config.game_filter.tcp_range}
										class="mt-1 w-full rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-2 font-mono text-xs"
									/>
								</div>
								<div>
									<label class="text-xs text-zinc-400" for="gfudp">GameFilter UDP порты</label>
									<input
										id="gfudp"
										type="text"
										bind:value={config.game_filter.udp_range}
										class="mt-1 w-full rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-2 font-mono text-xs"
									/>
								</div>
							</div>
							<button
								onclick={saveSettings}
								class="rounded-xl bg-indigo-500 px-4 py-2 text-xs font-semibold text-white hover:bg-indigo-400"
							>
								Сохранить настройки
							</button>
						</div>

						<!-- System Service -->
						<div class="flex flex-col justify-between space-y-4 rounded-2xl border border-zinc-800/80 bg-zinc-900/50 p-5">
							<div>
								<h3 class="text-sm font-semibold">Системный сервис (Автозапуск)</h3>
								<p class="mt-1 text-xs text-zinc-400">
									Устанавливает systemd-юнит на Linux или Windows Service на Windows для фоновой
									работы с выбранной стратегией.
								</p>
								<div class="mt-4 flex items-center gap-2 text-xs">
									<ShieldCheck
										class="h-4 w-4 {status?.service_installed ? 'text-emerald-400' : 'text-zinc-500'}"
									/>
									<span>
										Статус: {status?.service_installed
											? status.service_active
												? 'Установлен и активен'
												: 'Установлен (остановлен)'
											: 'Не установлен'}
									</span>
								</div>
							</div>
							<div class="flex gap-2">
								<button
									onclick={() => handleService(true)}
									disabled={busyAction !== null}
									class="flex-1 rounded-xl bg-emerald-500/20 px-3 py-2 text-xs font-semibold text-emerald-300 hover:bg-emerald-500/30"
								>
									Установить сервис
								</button>
								<button
									onclick={() => handleService(false)}
									disabled={busyAction !== null}
									class="flex-1 rounded-xl bg-rose-500/15 px-3 py-2 text-xs font-semibold text-rose-300 hover:bg-rose-500/25"
								>
									Удалить сервис
								</button>
							</div>
						</div>
					</div>
				{/if}

				<!-- Live Logs -->
				<div class="rounded-2xl border border-zinc-800/80 bg-zinc-900/50 p-5">
					<div class="mb-3 flex items-center justify-between">
						<div class="flex items-center gap-2 text-sm font-semibold">
							<Terminal class="h-4 w-4 text-zinc-400" />
							Логи ядра zapret
						</div>
						<button
							onclick={loadLogs}
							class="flex items-center gap-1.5 rounded-lg bg-zinc-800 px-3 py-1 text-xs hover:bg-zinc-700"
						>
							<RefreshCw class="h-3 w-3" />
							Обновить
						</button>
					</div>
					<pre
						class="max-h-64 overflow-y-auto rounded-xl border border-zinc-800 bg-zinc-950 p-3 font-mono text-[11px] leading-relaxed text-zinc-300"
					>{logs.length ? logs.join('\n') : 'Логи пока пусты. Запустите стратегию, чтобы увидеть вывод.'}</pre>
				</div>
			</div>
		{/if}
	</main>
</div>

<!-- Inspect Strategy Modal -->
{#if inspectPlan}
	<div class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
		<div class="max-h-[85vh] w-full max-w-3xl overflow-y-auto rounded-2xl border border-zinc-800 bg-zinc-900 p-6 shadow-2xl">
			<div class="flex items-start justify-between">
				<div>
					<h3 class="text-lg font-bold">{inspectPlan.strategy_name}</h3>
					<p class="text-xs text-zinc-400">
						Движок: {inspectPlan.engine} • Профилей: {inspectPlan.profile_names.length} • Аргументов: {inspectPlan.command_args.length}
					</p>
				</div>
				<button
					onclick={() => (inspectPlan = null)}
					class="rounded-lg p-1.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
				>
					<X class="h-4 w-4" />
				</button>
			</div>

			<div class="mt-4 grid grid-cols-2 gap-3 text-xs">
				<div class="rounded-xl bg-zinc-950 p-3">
					<div class="text-zinc-500">TCP порты</div>
					<div class="mt-1 font-mono text-zinc-200">{inspectPlan.tcp_ports.join(', ') || '—'}</div>
				</div>
				<div class="rounded-xl bg-zinc-950 p-3">
					<div class="text-zinc-500">UDP порты</div>
					<div class="mt-1 font-mono text-zinc-200">{inspectPlan.udp_ports.join(', ') || '—'}</div>
				</div>
			</div>

			<div class="mt-4">
				<div class="mb-1.5 text-xs font-medium text-zinc-400">
					Итоговая команда ({inspectPlan.binary_path})
				</div>
				<pre
					class="max-h-72 overflow-auto rounded-xl border border-zinc-800 bg-zinc-950 p-3 font-mono text-[11px] whitespace-pre-wrap text-indigo-200"
				>{inspectPlan.command_args.join('\n')}</pre>
			</div>
		</div>
	</div>
{/if}

<!-- Rename Strategy Modal -->
{#if renameTarget}
	<div class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
		<div class="w-full max-w-md rounded-2xl border border-zinc-800 bg-zinc-900 p-6 shadow-2xl">
			<div class="flex items-center justify-between">
				<h3 class="text-base font-bold">Редактировать запись в strategies.json</h3>
				<button
					onclick={() => (renameTarget = null)}
					class="rounded-lg p-1 text-zinc-400 hover:bg-zinc-800"
				>
					<X class="h-4 w-4" />
				</button>
			</div>
			<div class="mt-1 font-mono text-xs text-zinc-500">Файл: {renameTarget.file}</div>

			<div class="mt-4 space-y-3">
				<div>
					<label class="text-xs text-zinc-400" for="rn-name">Отображаемое название</label>
					<input
						id="rn-name"
						type="text"
						bind:value={renameName}
						class="mt-1 w-full rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-2 text-sm"
					/>
				</div>
				<div>
					<label class="text-xs text-zinc-400" for="rn-short">Короткое имя</label>
					<input
						id="rn-short"
						type="text"
						bind:value={renameShort}
						class="mt-1 w-full rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-2 text-sm"
					/>
				</div>
				<div>
					<label class="text-xs text-zinc-400" for="rn-desc">Описание</label>
					<textarea
						id="rn-desc"
						bind:value={renameDesc}
						rows={3}
						class="mt-1 w-full rounded-xl border border-zinc-800 bg-zinc-950 px-3 py-2 text-sm"
					></textarea>
				</div>
			</div>

			<div class="mt-5 flex justify-end gap-2">
				<button
					onclick={() => (renameTarget = null)}
					class="rounded-xl bg-zinc-800 px-4 py-2 text-xs font-medium hover:bg-zinc-700"
				>
					Отмена
				</button>
				<button
					onclick={submitRename}
					class="rounded-xl bg-indigo-500 px-4 py-2 text-xs font-semibold text-white hover:bg-indigo-400"
				>
					Сохранить
				</button>
			</div>
		</div>
	</div>
{/if}

<!-- Toast -->
{#if toast}
	<div
		class="fixed right-5 bottom-5 z-50 flex items-center gap-2 rounded-xl border px-4 py-3 text-sm shadow-xl {toast.kind ===
		'ok'
			? 'border-emerald-500/40 bg-zinc-900 text-emerald-300'
			: 'border-rose-500/40 bg-zinc-900 text-rose-300'}"
	>
		<span>{toast.text}</span>
	</div>
{/if}
