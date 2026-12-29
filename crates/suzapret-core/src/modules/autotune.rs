// Copyright (c) 2026 KRM Tech Software

use crate::config::AppConfig;
use crate::error::Result;
use crate::paths::AppPaths;
use crate::runner::ZapretRunner;
use crate::strategy::{Engine, StrategyCatalog};
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeTarget {
    pub name: String,
    pub url: Option<String>,
    pub ping_host: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetCheckResult {
    pub name: String,
    pub url: String,
    pub ok: bool,
    pub status_code: Option<u16>,
    pub latency_ms: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StrategyTestResult {
    pub strategy_id: String,
    pub strategy_name: String,
    pub strategy_file: String,
    pub engine: Engine,
    pub passed_count: usize,
    pub total_count: usize,
    pub success_rate: f64,
    pub avg_latency_ms: u64,
    pub score: f64,
    pub start_error: Option<String>,
    pub targets: Vec<TargetCheckResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutotuneProgress {
    pub current_index: usize,
    pub total_strategies: usize,
    pub strategy_id: String,
    pub strategy_name: String,
    pub last_result: Option<StrategyTestResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutotuneOptions {
    /// Optional explicit subset of strategy IDs to test. If empty, tests all `autotune_enabled` strategies.
    pub strategy_ids: Vec<String>,
    /// Custom HTTPS URLs to test instead of `assets/targets.txt`.
    pub custom_urls: Vec<String>,
    /// Request timeout per target in milliseconds (default: 4000).
    pub timeout_ms: u64,
    /// Delay after starting zapret before probing in milliseconds (default: 1200).
    pub warmup_ms: u64,
    /// Stop early as soon as a strategy achieves 100% pass rate.
    pub stop_on_first_perfect: bool,
    /// Maximum number of concurrent HTTP probes per strategy.
    pub concurrency: usize,
    /// Automatically save & keep the best strategy running after completion.
    pub apply_best: bool,
}

impl Default for AutotuneOptions {
    fn default() -> Self {
        Self {
            strategy_ids: Vec::new(),
            custom_urls: Vec::new(),
            timeout_ms: 4000,
            warmup_ms: 1200,
            stop_on_first_perfect: false,
            concurrency: 8,
            apply_best: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutotuneReport {
    pub tested_count: usize,
    pub target_count: usize,
    pub best_strategy_id: Option<String>,
    pub best_strategy_name: Option<String>,
    pub applied: bool,
    pub duration_ms: u64,
    pub results: Vec<StrategyTestResult>,
}

/// Parse `assets/targets.txt` (Flowseal format: `Key = "https://..."` or `Key = "PING:1.1.1.1"`).
pub fn load_targets(paths: &AppPaths) -> Vec<ProbeTarget> {
    let file = paths.targets_file();
    let raw = std::fs::read_to_string(&file).unwrap_or_default();
    let mut targets = parse_targets_content(&raw);
    if targets.is_empty() {
        targets = default_targets();
    }
    targets
}

pub fn parse_targets_content(content: &str) -> Vec<ProbeTarget> {
    let mut targets = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let name = key.trim().to_string();
        let val = val.trim().trim_matches('"').trim_matches('\'');
        if let Some(ip) = val.strip_prefix("PING:") {
            targets.push(ProbeTarget {
                name,
                url: None,
                ping_host: ip.trim().to_string(),
            });
        } else if val.starts_with("http://") || val.starts_with("https://") {
            let host = val
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .split('/')
                .next()
                .unwrap_or(val)
                .to_string();
            targets.push(ProbeTarget {
                name,
                url: Some(val.to_string()),
                ping_host: host,
            });
        }
    }
    targets
}

fn default_targets() -> Vec<ProbeTarget> {
    vec![
        ProbeTarget {
            name: "DiscordMain".into(),
            url: Some("https://discord.com".into()),
            ping_host: "discord.com".into(),
        },
        ProbeTarget {
            name: "DiscordGateway".into(),
            url: Some("https://gateway.discord.gg".into()),
            ping_host: "gateway.discord.gg".into(),
        },
        ProbeTarget {
            name: "YouTubeWeb".into(),
            url: Some("https://www.youtube.com".into()),
            ping_host: "www.youtube.com".into(),
        },
        ProbeTarget {
            name: "YouTubeImage".into(),
            url: Some("https://i.ytimg.com".into()),
            ping_host: "i.ytimg.com".into(),
        },
        ProbeTarget {
            name: "YouTubeVideoRedirect".into(),
            url: Some("https://redirector.googlevideo.com".into()),
            ping_host: "redirector.googlevideo.com".into(),
        },
    ]
}

/// Probe a list of HTTP/HTTPS targets concurrently without changing the running strategy.
pub async fn probe_targets(
    targets: &[ProbeTarget],
    timeout_ms: u64,
    concurrency: usize,
) -> Vec<TargetCheckResult> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms))
        .connect_timeout(Duration::from_millis(timeout_ms.min(3500)))
        .redirect(reqwest::redirect::Policy::limited(3))
        .user_agent("Mozilla/5.0 (compatible; SuZapret-Probe/0.1)")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    let http_targets: Vec<ProbeTarget> = targets
        .iter()
        .filter(|t| t.url.is_some())
        .cloned()
        .collect();

    stream::iter(http_targets)
        .map(|target| {
            let client = client.clone();
            async move {
                let url = target.url.clone().unwrap_or_default();
                let start = Instant::now();
                match client.get(&url).send().await {
                    Ok(resp) => {
                        let code = resp.status().as_u16();
                        let ok = matches!(code, 200..=399 | 401 | 403 | 404 | 405);
                        TargetCheckResult {
                            name: target.name,
                            url,
                            ok,
                            status_code: Some(code),
                            latency_ms: start.elapsed().as_millis() as u64,
                            error: if ok {
                                None
                            } else {
                                Some(format!("HTTP {code}"))
                            },
                        }
                    }
                    Err(e) => TargetCheckResult {
                        name: target.name,
                        url,
                        ok: false,
                        status_code: None,
                        latency_ms: start.elapsed().as_millis() as u64,
                        error: Some(summarize_reqwest_error(&e)),
                    },
                }
            }
        })
        .buffer_unordered(concurrency.max(1))
        .collect()
        .await
}

/// Automatically iterate over candidate strategies, benchmark each against targets, and rank them.
pub async fn run_autotune<F>(
    paths: &AppPaths,
    catalog: &StrategyCatalog,
    config: &mut AppConfig,
    options: AutotuneOptions,
    mut on_progress: F,
) -> Result<AutotuneReport>
where
    F: FnMut(AutotuneProgress),
{
    let started = Instant::now();
    let runner = ZapretRunner::new(paths.clone());

    // Build target list
    let targets: Vec<ProbeTarget> = if !options.custom_urls.is_empty() {
        options
            .custom_urls
            .iter()
            .enumerate()
            .map(|(idx, raw)| {
                let url = if raw.starts_with("http://") || raw.starts_with("https://") {
                    raw.clone()
                } else {
                    format!("https://{raw}")
                };
                let host = url
                    .trim_start_matches("https://")
                    .trim_start_matches("http://")
                    .split('/')
                    .next()
                    .unwrap_or(&url)
                    .to_string();
                ProbeTarget {
                    name: format!("Custom#{}", idx + 1),
                    url: Some(url),
                    ping_host: host,
                }
            })
            .collect()
    } else {
        load_targets(paths)
    };

    let http_target_count = targets.iter().filter(|t| t.url.is_some()).count();

    // Select candidate strategies
    let candidates: Vec<_> = if !options.strategy_ids.is_empty() {
        options
            .strategy_ids
            .iter()
            .filter_map(|q| catalog.find(q).ok())
            .filter(|s| s.available)
            .cloned()
            .collect()
    } else {
        catalog
            .available_strategies(None)
            .into_iter()
            .filter(|s| s.autotune_enabled)
            .filter(|s| paths.engine_binary_path(s.engine).is_file())
            .cloned()
            .collect()
    };

    let total = candidates.len();
    let mut results = Vec::with_capacity(total);

    for (idx, strat) in candidates.iter().enumerate() {
        on_progress(AutotuneProgress {
            current_index: idx + 1,
            total_strategies: total,
            strategy_id: strat.id.clone(),
            strategy_name: strat.name.clone(),
            last_result: results.last().cloned(),
        });

        let start_res = runner.start(catalog, config, Some(&strat.id));
        let test_result = match start_res {
            Err(e) => StrategyTestResult {
                strategy_id: strat.id.clone(),
                strategy_name: strat.name.clone(),
                strategy_file: strat.file.clone(),
                engine: strat.engine,
                passed_count: 0,
                total_count: http_target_count,
                success_rate: 0.0,
                avg_latency_ms: 0,
                score: 0.0,
                start_error: Some(e.to_string()),
                targets: Vec::new(),
            },
            Ok(_) => {
                tokio::time::sleep(Duration::from_millis(options.warmup_ms)).await;
                let probe_res = probe_targets(&targets, options.timeout_ms, options.concurrency).await;
                let _ = runner.stop(config);

                let passed = probe_res.iter().filter(|r| r.ok).count();
                let total_probes = probe_res.len().max(1);
                let success_rate = (passed as f64) / (total_probes as f64) * 100.0;
                let ok_latencies: Vec<u64> = probe_res
                    .iter()
                    .filter(|r| r.ok)
                    .map(|r| r.latency_ms)
                    .collect();
                let avg_latency_ms = if ok_latencies.is_empty() {
                    0
                } else {
                    ok_latencies.iter().sum::<u64>() / (ok_latencies.len() as u64)
                };

                // Composite score: primarily success_rate (0..100), tie-broken by lower latency
                let latency_bonus = if passed > 0 {
                    (2000.0 - (avg_latency_ms.min(2000) as f64)) / 2000.0 * 5.0
                } else {
                    0.0
                };
                let score = success_rate + latency_bonus;

                StrategyTestResult {
                    strategy_id: strat.id.clone(),
                    strategy_name: strat.name.clone(),
                    strategy_file: strat.file.clone(),
                    engine: strat.engine,
                    passed_count: passed,
                    total_count: probe_res.len(),
                    success_rate,
                    avg_latency_ms,
                    score,
                    start_error: None,
                    targets: probe_res,
                }
            }
        };

        let is_perfect = test_result.total_count > 0
            && test_result.passed_count == test_result.total_count;
        results.push(test_result);

        if options.stop_on_first_perfect && is_perfect {
            break;
        }
    }

    // Sort best-first by score descending
    results.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let best = results.first().filter(|r| r.passed_count > 0);
    let best_id = best.map(|b| b.strategy_id.clone());
    let best_name = best.map(|b| b.strategy_name.clone());

    let mut applied = false;
    if options.apply_best {
        if let Some(ref id) = best_id {
            config.active_strategy = id.clone();
            config.save(paths)?;
            if runner.start(catalog, config, Some(id)).is_ok() {
                applied = true;
            }
        }
    }

    Ok(AutotuneReport {
        tested_count: results.len(),
        target_count: http_target_count,
        best_strategy_id: best_id,
        best_strategy_name: best_name,
        applied,
        duration_ms: started.elapsed().as_millis() as u64,
        results,
    })
}

fn summarize_reqwest_error(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "Таймаут соединения".into()
    } else if err.is_connect() {
        "Сброс/отказ соединения (DPI/блок)".into()
    } else {
        err.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flowseal_targets_txt() {
        let sample = r#"
# comment
DiscordMain = "https://discord.com"
YouTubeWeb  = "https://www.youtube.com"
CloudflareDNS1111 = "PING:1.1.1.1"
"#;
        let targets = parse_targets_content(sample);
        assert_eq!(targets.len(), 3);
        assert_eq!(targets[0].name, "DiscordMain");
        assert_eq!(targets[0].url.as_deref(), Some("https://discord.com"));
        assert_eq!(targets[2].url, None);
        assert_eq!(targets[2].ping_host, "1.1.1.1");
    }
}
