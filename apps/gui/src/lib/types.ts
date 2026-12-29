// Copyright (c) 2026 KRM Tech Software

export type Engine = 'zapret2' | 'zapret1';
export type GameFilterMode = 'disabled' | 'all' | 'tcp' | 'udp';
export type YoutubeWsMode = 'disabled' | 'ws-fake' | 'ws-disorder' | 'ws-disorder2';
export type IpsetMode = 'loaded' | 'any' | 'none';
export type FirewallBackendKind = 'auto' | 'nftables' | 'iptables';
export type CheckSeverity = 'ok' | 'warning' | 'error';
export type ActiveFakeSlot = 'discord_udp' | 'game_udp';

export interface GameFilterConfig {
	mode: GameFilterMode;
	tcp_range: string;
	udp_range: string;
}

export interface LinuxConfig {
	interface: string;
	firewall_backend: FirewallBackendKind;
	queue_num: number;
	fwmark: string;
}

export interface AppConfig {
	active_strategy: string;
	game_filter: GameFilterConfig;
	youtube_ws: YoutubeWsMode;
	ipset_mode: IpsetMode;
	auto_check_updates: boolean;
	start_minimized: boolean;
	linux: LinuxConfig;
}

export interface RuntimeState {
	pid: number;
	strategy_id: string;
	strategy_name: string;
	strategy_file: string;
	engine: Engine;
	binary_path: string;
	firewall_backend: string | null;
	tcp_ports: string[];
	udp_ports: string[];
	started_at: string;
}

export interface RunnerStatus {
	running: boolean;
	state: RuntimeState | null;
	platform: string;
	engine_v2_installed: boolean;
	engine_v1_installed: boolean;
	service_installed: boolean;
	service_active: boolean;
	daemon_connected: boolean;
	daemon_privileged: boolean;
}

export interface DaemonInfo {
	pid: number;
	privileged: boolean;
	endpoint: string;
	version: string;
}

export interface StrategyEntry {
	id: string;
	file: string;
	name: string;
	short_name: string;
	description: string;
	engine: Engine;
	source: 'flowseal' | 'linux-custom' | 'user';
	category: string;
	tags: string[];
	recommended: boolean;
	order: number;
	supports_game_filter: boolean;
	supports_youtube_ws: boolean;
	autotune_enabled: boolean;
}

export interface DryRunPlan {
	strategy_id: string;
	strategy_name: string;
	engine: Engine;
	binary_path: string;
	binary_exists: boolean;
	working_dir: string;
	tcp_ports: string[];
	udp_ports: string[];
	command_args: string[];
	profile_names: string[];
	firewall_backend: string | null;
}

export interface TargetCheckResult {
	name: string;
	url: string;
	ok: boolean;
	status_code: number | null;
	latency_ms: number;
	error: string | null;
}

export interface StrategyTestResult {
	strategy_id: string;
	strategy_name: string;
	strategy_file: string;
	engine: Engine;
	passed_count: number;
	total_count: number;
	success_rate: number;
	avg_latency_ms: number;
	score: number;
	start_error: string | null;
	targets: TargetCheckResult[];
}

export interface AutotuneProgress {
	current_index: number;
	total_strategies: number;
	strategy_id: string;
	strategy_name: string;
	last_result: StrategyTestResult | null;
}

export interface AutotuneOptions {
	strategy_ids: string[];
	custom_urls: string[];
	timeout_ms: number;
	warmup_ms: number;
	stop_on_first_perfect: boolean;
	concurrency: number;
	apply_best: boolean;
}

export interface AutotuneReport {
	tested_count: number;
	target_count: number;
	best_strategy_id: string | null;
	best_strategy_name: string | null;
	applied: boolean;
	duration_ms: number;
	results: StrategyTestResult[];
}

export interface DiagnosticItem {
	id: string;
	title: string;
	severity: CheckSeverity;
	message: string;
	hint: string | null;
}

export interface DoctorReport {
	platform: string;
	passed: number;
	warnings: number;
	errors: number;
	items: DiagnosticItem[];
}

export interface ListFileInfo {
	name: string;
	editable: boolean;
	description: string;
	entry_count: number;
	content: string;
}

export interface FakeBlobInfo {
	name: string;
	file: string;
	size_bytes: number;
	sha256: string;
	is_active_discord: boolean;
	is_active_game: boolean;
}

export interface AssetsSyncReport {
	version: string;
	strategies_updated: number;
	lua_updated: number;
	blobs_updated: number;
	lists_updated: number;
}
