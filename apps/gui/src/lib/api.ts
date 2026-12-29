// Copyright (c) 2026 KRM Tech Software

import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
	ActiveFakeSlot,
	AppConfig,
	AssetsSyncReport,
	AutotuneOptions,
	AutotuneProgress,
	AutotuneReport,
	DaemonInfo,
	DoctorReport,
	DryRunPlan,
	Engine,
	FakeBlobInfo,
	IpsetMode,
	ListFileInfo,
	RunnerStatus,
	RuntimeState,
	StrategyEntry
} from './types';

export const api = {
	elevateDaemon: () => invoke<DaemonInfo>('elevate_daemon'),
	minimizeToTray: () => invoke<void>('minimize_to_tray'),
	getStatus: () => invoke<RunnerStatus>('get_status'),
	getConfig: () => invoke<AppConfig>('get_config'),
	saveConfig: (config: AppConfig) => invoke<AppConfig>('save_config', { config }),
	listStrategies: () => invoke<StrategyEntry[]>('list_strategies'),
	inspectStrategy: (strategy: string) => invoke<DryRunPlan>('inspect_strategy', { strategy }),
	renameStrategy: (
		strategy: string,
		name: string,
		shortName?: string,
		description?: string
	) =>
		invoke<StrategyEntry>('rename_strategy', {
			strategy,
			name,
			shortName: shortName ?? null,
			description: description ?? null
		}),
	startZapret: (strategy?: string) =>
		invoke<RuntimeState>('start_zapret', { strategy: strategy ?? null }),
	stopZapret: () => invoke<void>('stop_zapret'),
	runAutotune: (options: AutotuneOptions) => invoke<AutotuneReport>('run_autotune', { options }),
	runDoctor: () => invoke<DoctorReport>('run_doctor'),
	listLists: () => invoke<ListFileInfo[]>('list_lists'),
	saveList: (name: string, content: string) => invoke<void>('save_list', { name, content }),
	setIpsetMode: (mode: IpsetMode) => invoke<IpsetMode>('set_ipset_mode', { mode }),
	listFakes: () => invoke<FakeBlobInfo[]>('list_fakes'),
	setActiveFake: (slot: ActiveFakeSlot, file: string) =>
		invoke<void>('set_active_fake', { slot, file }),
	downloadBinaries: (engine: Engine, version?: string) =>
		invoke<unknown>('download_binaries', { engine, version: version ?? null }),
	syncAssets: () => invoke<AssetsSyncReport>('sync_assets'),
	installService: () => invoke<string>('install_service'),
	removeService: () => invoke<string>('remove_service'),
	listInterfaces: () => invoke<string[]>('list_interfaces'),
	tailLogs: (lines = 120) => invoke<string[]>('tail_logs', { lines }),

	onAutotuneProgress: (cb: (p: AutotuneProgress) => void): Promise<UnlistenFn> =>
		listen<AutotuneProgress>('autotune://progress', (e) => cb(e.payload)),
	onStatusChanged: (cb: () => void): Promise<UnlistenFn> =>
		listen('status://changed', () => cb())
};
