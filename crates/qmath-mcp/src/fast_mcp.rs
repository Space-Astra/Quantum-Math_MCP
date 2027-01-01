//! Native Pure-Rust `--fast-mcp` Mode (`quantummath-fast`).
//!
//! Collapses all 40 tool schemas into compact tools (`qm_eval`, `qm_batch`, `qm_call`, `qm_status`,
//! and `qm_config` MCP App) directly inside the single native `quantummath-mcp.exe` binary:
//! - Persistent runtime configuration (`--data-dir` / `fast_config.json`)
//! - Interactive MCP App configuration UI (`ui://quantummath/config.html`, MIME `text/html;profile=mcp-app`)
//! - App-only tools (`qm_app_get_config`, `qm_app_save_config`, `qm_app_action`) hidden from the model
//! - LRU caching (live-reconfigurable), stale `session_ref` stripping, parallel batching, pipelines,
//!   live Lean 4 / Lake / Mathlib runtime overrides, and inline PNG forwarding (`include_image: true`).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use qmath_kernel::QuantumMathKernel;
use qmath_kernel::lean::export::{LeanRuntimeOverrides, detect_lean_toolchain, set_lean_runtime_overrides};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{prompts, resources};

const FAST_SERVER_NAME: &str = "quantummath-fast";
const FAST_SERVER_VERSION: &str = "1.2.0";
const SUPPORTED_PROTOCOL_VERSION: &str = "2024-11-05";
const CONFIG_APP_URI: &str = "ui://quantummath/config.html";
const CONFIG_APP_MIME: &str = "text/html;profile=mcp-app";
const CONFIG_APP_HTML: &str = include_str!("config_app.html");
const MAX_BATCH_CALLS: usize = 32;
const MAX_LATENCY_SAMPLES: usize = 200;
const NON_CACHEABLE_TOOLS: &[&str] = &["session_manage", "lean_prove", "math_plot"];
const COMPACT_KEEP_KEYS: &[&str] = &[
    "ok",
    "engine",
    "operation",
    "exact",
    "approx",
    "latex",
    "is_exact",
    "all_exact",
    "result",
    "warnings",
    "error",
    "hint",
    "session_ref",
    "elapsed_ms",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FastMcpConfig {
    pub workers: usize,
    pub default_timeout_ms: u64,
    pub cache_max_entries: usize,
    pub cache_ttl_ms: u64,
    pub compact_default: bool,
    #[serde(default)]
    pub lean_bin: String,
    #[serde(default)]
    pub lake_bin: String,
    #[serde(default)]
    pub elan_bin: String,
    #[serde(default)]
    pub default_project_dir: String,
}

impl FastMcpConfig {
    fn defaults_from_env(startup_workers: usize) -> Self {
        let cache_max_entries = std::env::var("QMATH_CACHE_MAX")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(256)
            .min(2048);
        let cache_ttl_ms = std::env::var("QMATH_CACHE_TTL_MS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(300_000)
            .min(3_600_000);
        let default_timeout_ms = std::env::var("QMATH_TIMEOUT_MS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(10_000)
            .clamp(100, 120_000);
        Self {
            workers: startup_workers.clamp(1, 16),
            default_timeout_ms,
            cache_max_entries,
            cache_ttl_ms,
            compact_default: true,
            lean_bin: String::new(),
            lake_bin: String::new(),
            elan_bin: String::new(),
            default_project_dir: String::new(),
        }
    }

    fn normalize(&mut self) {
        self.workers = self.workers.clamp(1, 16);
        self.default_timeout_ms = self.default_timeout_ms.clamp(100, 120_000);
        self.cache_max_entries = self.cache_max_entries.min(2048);
        self.cache_ttl_ms = self.cache_ttl_ms.min(3_600_000);
        self.lean_bin = self.lean_bin.trim().to_string();
        self.lake_bin = self.lake_bin.trim().to_string();
        self.elan_bin = self.elan_bin.trim().to_string();
        self.default_project_dir = self.default_project_dir.trim().to_string();
    }

    fn to_lean_overrides(&self) -> LeanRuntimeOverrides {
        LeanRuntimeOverrides {
            lean_bin: (!self.lean_bin.is_empty()).then(|| self.lean_bin.clone()),
            lake_bin: (!self.lake_bin.is_empty()).then(|| self.lake_bin.clone()),
            elan_bin: (!self.elan_bin.is_empty()).then(|| self.elan_bin.clone()),
            default_project_dir: (!self.default_project_dir.is_empty())
                .then(|| self.default_project_dir.clone()),
        }
    }
}

#[derive(Clone)]
struct CacheEntry {
    at: Instant,
    payload: Value,
    engine_ms: Option<f64>,
    has_image: bool,
    image_b64: Option<String>,
}

struct LruCache {
    max_entries: usize,
    ttl: Duration,
    order: VecDeque<String>,
    map: HashMap<String, CacheEntry>,
}

impl LruCache {
    fn new(max_entries: usize, ttl: Duration) -> Self {
        Self {
            max_entries,
            ttl,
            order: VecDeque::new(),
            map: HashMap::new(),
        }
    }

    fn reconfigure(&mut self, max_entries: usize, ttl: Duration) {
        self.max_entries = max_entries;
        self.ttl = ttl;
        if self.max_entries == 0 || self.ttl.is_zero() {
            self.clear();
            return;
        }
        while self.map.len() > self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn get(&mut self, key: &str) -> Option<CacheEntry> {
        if self.max_entries == 0 || self.ttl.is_zero() {
            return None;
        }
        let entry = self.map.get(key)?.clone();
        if entry.at.elapsed() > self.ttl {
            self.map.remove(key);
            self.order.retain(|k| k != key);
            return None;
        }
        self.order.retain(|k| k != key);
        self.order.push_back(key.to_string());
        Some(entry)
    }

    fn set(&mut self, key: String, entry: CacheEntry) {
        if self.max_entries == 0 || self.ttl.is_zero() {
            return;
        }
        if self.map.contains_key(&key) {
            self.order.retain(|k| k != &key);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, entry);
        while self.map.len() > self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn clear(&mut self) -> usize {
        let count = self.map.len();
        self.map.clear();
        self.order.clear();
        count
    }

    fn len(&self) -> usize {
        self.map.len()
    }
}

struct Metrics {
    calls: u64,
    errors: u64,
    cache_hits: u64,
    cache_misses: u64,
    wall_samples: VecDeque<f64>,
    engine_samples: VecDeque<f64>,
}

impl Metrics {
    fn new() -> Self {
        Self {
            calls: 0,
            errors: 0,
            cache_hits: 0,
            cache_misses: 0,
            wall_samples: VecDeque::new(),
            engine_samples: VecDeque::new(),
        }
    }

    fn record_wall(&mut self, ms: f64) {
        if ms.is_finite() {
            self.wall_samples.push_back(ms);
            if self.wall_samples.len() > MAX_LATENCY_SAMPLES {
                self.wall_samples.pop_front();
            }
        }
    }

    fn record_engine(&mut self, ms: f64) {
        if ms.is_finite() {
            self.engine_samples.push_back(ms);
            if self.engine_samples.len() > MAX_LATENCY_SAMPLES {
                self.engine_samples.pop_front();
            }
        }
    }
}

pub struct FastMcpState {
    pub kernel: Arc<QuantumMathKernel>,
    started_at: Instant,
    startup_workers: usize,
    config_path: Option<PathBuf>,
    config: Mutex<FastMcpConfig>,
    cache: Mutex<LruCache>,
    metrics: Mutex<Metrics>,
}

struct CallResult {
    ok: bool,
    cached: bool,
    wall_ms: f64,
    engine_ms: Option<f64>,
    image_b64: Option<String>,
    payload: Value,
}

impl FastMcpState {
    pub fn new(
        kernel: Arc<QuantumMathKernel>,
        startup_workers: usize,
        data_dir: Option<PathBuf>,
    ) -> Self {
        let config_path = data_dir.map(|d| d.join("fast_config.json"));
        let mut cfg = FastMcpConfig::defaults_from_env(startup_workers);
        if let Some(ref p) = config_path
            && p.is_file()
            && let Ok(raw) = std::fs::read_to_string(p)
            && let Ok(mut loaded) = serde_json::from_str::<FastMcpConfig>(&raw)
        {
            loaded.normalize();
            cfg = loaded;
        }
        set_lean_runtime_overrides(cfg.to_lean_overrides());
        let cache = LruCache::new(cfg.cache_max_entries, Duration::from_millis(cfg.cache_ttl_ms));
        Self {
            kernel,
            started_at: Instant::now(),
            startup_workers: startup_workers.clamp(1, 16),
            config_path,
            config: Mutex::new(cfg),
            cache: Mutex::new(cache),
            metrics: Mutex::new(Metrics::new()),
        }
    }

    pub fn startup_workers(&self) -> usize {
        self.startup_workers
    }

    fn current_config(&self) -> FastMcpConfig {
        self.config
            .lock()
            .map(|c| c.clone())
            .unwrap_or_else(|_| FastMcpConfig::defaults_from_env(self.startup_workers))
    }

    fn persist_config(&self, cfg: &FastMcpConfig) -> Result<bool, String> {
        let Some(ref path) = self.config_path else {
            return Ok(false);
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed creating config dir '{}': {e}", parent.display()))?;
        }
        let json_text = serde_json::to_string_pretty(cfg)
            .map_err(|e| format!("Failed serializing config: {e}"))?;
        let tmp_path = path.with_extension("json.tmp");
        std::fs::write(&tmp_path, format!("{json_text}\n"))
            .map_err(|e| format!("Failed writing temp config '{}': {e}", tmp_path.display()))?;
        if let Err(e) = std::fs::rename(&tmp_path, path) {
            // Windows rename may fail if target is temporarily locked; fallback to direct write.
            let _ = std::fs::remove_file(&tmp_path);
            std::fs::write(path, format!("{json_text}\n"))
                .map_err(|_| format!("Failed saving config '{}': {e}", path.display()))?;
        }
        Ok(true)
    }

    fn save_config(&self, patch: &Value) -> Result<Value, String> {
        let mut cfg = self.current_config();
        if let Some(obj) = patch.as_object() {
            if let Some(v) = obj.get("workers").and_then(Value::as_u64) {
                cfg.workers = v as usize;
            }
            if let Some(v) = obj.get("default_timeout_ms").and_then(Value::as_u64) {
                cfg.default_timeout_ms = v;
            }
            if let Some(v) = obj.get("cache_max_entries").and_then(Value::as_u64) {
                cfg.cache_max_entries = v as usize;
            }
            if let Some(v) = obj.get("cache_ttl_ms").and_then(Value::as_u64) {
                cfg.cache_ttl_ms = v;
            }
            if let Some(v) = obj.get("compact_default").and_then(Value::as_bool) {
                cfg.compact_default = v;
            }
            if let Some(v) = obj.get("lean_bin").and_then(Value::as_str) {
                cfg.lean_bin = v.to_string();
            }
            if let Some(v) = obj.get("lake_bin").and_then(Value::as_str) {
                cfg.lake_bin = v.to_string();
            }
            if let Some(v) = obj.get("elan_bin").and_then(Value::as_str) {
                cfg.elan_bin = v.to_string();
            }
            if let Some(v) = obj.get("default_project_dir").and_then(Value::as_str) {
                cfg.default_project_dir = v.to_string();
            }
        }
        cfg.normalize();

        let persisted = self.persist_config(&cfg)?;
        if let Ok(mut guard) = self.config.lock() {
            *guard = cfg.clone();
        }
        if let Ok(mut cache) = self.cache.lock() {
            cache.reconfigure(cfg.cache_max_entries, Duration::from_millis(cfg.cache_ttl_ms));
        }
        set_lean_runtime_overrides(cfg.to_lean_overrides());

        let mut snapshot = self.config_snapshot(None);
        snapshot["saved"] = Value::Bool(true);
        snapshot["persisted"] = Value::Bool(persisted);
        if cfg.workers != self.startup_workers {
            snapshot["workers_restart_note"] = Value::String(format!(
                "qm_batch 并行度已改为 {}；stdio 监听线程 ({}) 刷新 MCP 后更新",
                cfg.workers, self.startup_workers
            ));
        }
        Ok(snapshot)
    }

    fn reset_config(&self) -> Result<Value, String> {
        let defaults = FastMcpConfig::defaults_from_env(self.startup_workers);
        let patch = serde_json::to_value(defaults).map_err(|e| e.to_string())?;
        self.save_config(&patch)
    }

    fn config_snapshot(&self, lean_project_override: Option<&str>) -> Value {
        let cfg = self.current_config();
        let proj = lean_project_override
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or((!cfg.default_project_dir.is_empty()).then_some(cfg.default_project_dir.as_str()));
        let lean_status = detect_lean_toolchain(proj);
        let persisted = self.config_path.as_ref().is_some_and(|p| p.is_file());
        json!({
            "server": {
                "name": FAST_SERVER_NAME,
                "version": FAST_SERVER_VERSION,
                "mode": "native_rust_fast_mcp",
                "binary_path": std::env::current_exe().ok().map(|p| p.display().to_string()),
            },
            "config_path": self.config_path.as_ref().map(|p| p.display().to_string()),
            "persisted": persisted,
            "config": cfg,
            "stats": self.stats(),
            "lean_status": lean_status,
        })
    }

    fn is_cacheable(
        &self,
        cfg: &FastMcpConfig,
        tool: &str,
        args: &Map<String, Value>,
        nocache: bool,
    ) -> bool {
        if nocache || cfg.cache_max_entries == 0 || cfg.cache_ttl_ms == 0 || NON_CACHEABLE_TOOLS.contains(&tool) {
            return false;
        }
        if args
            .get("session")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
        {
            return false;
        }
        if tool == "wolfram_eval" {
            let expr = args.get("expression").and_then(Value::as_str).unwrap_or("");
            if has_stateful_wolfram_syntax(expr) {
                return false;
            }
        }
        true
    }

    fn call_tool(
        &self,
        tool: &str,
        raw_args: &Value,
        compact_override: Option<bool>,
        timeout_ms: Option<u64>,
        nocache: bool,
    ) -> CallResult {
        let cfg = self.current_config();
        let compact = compact_override.unwrap_or(cfg.compact_default);
        let mut args = raw_args.as_object().cloned().unwrap_or_default();
        let effective_timeout = timeout_ms
            .or_else(|| args.get("timeout_ms").and_then(Value::as_u64))
            .unwrap_or(cfg.default_timeout_ms)
            .clamp(50, 120_000);

        let cacheable = self.is_cacheable(&cfg, tool, &args, nocache);
        let cache_key = if cacheable {
            let mut key_args = args.clone();
            key_args.remove("timeout_ms");
            Some(format!("{tool}:{}", canonical_json(&Value::Object(key_args))))
        } else {
            None
        };

        if let Ok(mut m) = self.metrics.lock() {
            m.calls += 1;
        }

        if let Some(ref key) = cache_key {
            let hit = self.cache.lock().ok().and_then(|mut c| c.get(key));
            if let Some(entry) = hit {
                if let Ok(mut m) = self.metrics.lock() {
                    m.cache_hits += 1;
                    m.record_wall(0.02);
                }
                let mut payload = if compact {
                    compact_payload(&entry.payload, entry.has_image)
                } else {
                    entry.payload
                };
                if let Some(obj) = payload.as_object_mut() {
                    obj.remove("session_ref");
                }
                return CallResult {
                    ok: true,
                    cached: true,
                    wall_ms: 0.02,
                    engine_ms: entry.engine_ms,
                    image_b64: entry.image_b64,
                    payload,
                };
            }
            if let Ok(mut m) = self.metrics.lock() {
                m.cache_misses += 1;
            }
        }

        args.entry("timeout_ms".to_string())
            .or_insert_with(|| json!(effective_timeout));

        let t0 = Instant::now();
        let args_val = Value::Object(args);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.kernel.dispatch(tool, &args_val)
        }));
        let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let (ok, payload, image_b64) = match outcome {
            Ok(kresp) => {
                let p = kresp.to_mcp_text_json();
                let payload_ok = p.get("ok").and_then(Value::as_bool).unwrap_or(true);
                (kresp.ok && payload_ok, p, kresp.image_png_base64)
            }
            Err(_) => (
                false,
                json!({ "ok": false, "error": "Internal kernel panic caught safely." }),
                None,
            ),
        };

        let engine_ms = payload.get("elapsed_ms").and_then(Value::as_f64);
        let has_image = image_b64.is_some();

        if let Ok(mut m) = self.metrics.lock() {
            m.record_wall(wall_ms);
            if let Some(ems) = engine_ms {
                m.record_engine(ems);
            }
            if !ok {
                m.errors += 1;
            }
        }

        if let Some(key) = cache_key
            && ok
            && should_cache_response(&payload)
            && let Ok(mut c) = self.cache.lock()
        {
            c.set(
                key,
                CacheEntry {
                    at: Instant::now(),
                    payload: payload.clone(),
                    engine_ms,
                    has_image,
                    image_b64: image_b64.clone(),
                },
            );
        }

        let out_payload = if compact {
            compact_payload(&payload, has_image)
        } else {
            payload
        };

        CallResult {
            ok,
            cached: false,
            wall_ms,
            engine_ms,
            image_b64,
            payload: out_payload,
        }
    }

    fn batch(&self, args: &Value) -> Result<Value, String> {
        let calls = args
            .get("calls")
            .and_then(Value::as_array)
            .ok_or_else(|| "calls must be a non-empty array.".to_string())?;
        if calls.is_empty() {
            return Err("calls must be a non-empty array.".into());
        }
        if calls.len() > MAX_BATCH_CALLS {
            return Err(format!(
                "Batch capped at {MAX_BATCH_CALLS} calls (got {}).",
                calls.len()
            ));
        }
        let cfg = self.current_config();
        let mode = if args.get("mode").and_then(Value::as_str) == Some("pipeline") {
            "pipeline"
        } else {
            "parallel"
        };
        let stop_on_error = args
            .get("stop_on_error")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let shared_session = args
            .get("session")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let compact = args.get("compact").and_then(Value::as_bool);
        let batch_timeout = args.get("timeout_ms").and_then(Value::as_u64);

        struct Normalized {
            id: Value,
            tool: String,
            args: Value,
            nocache: bool,
        }

        let mut normalized = Vec::with_capacity(calls.len());
        for (idx, item) in calls.iter().enumerate() {
            let tool = item
                .get("tool")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("Batch item #{idx} is missing 'tool'."))?
                .to_string();
            let mut item_args = item
                .get("args")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(op) = item.get("operation").and_then(Value::as_str)
                && !item_args.contains_key("operation")
            {
                item_args.insert("operation".into(), Value::String(op.to_string()));
            }
            if let Some(sess) = shared_session
                && !item_args.contains_key("session")
                && tool != "formal_verify"
                && tool != "lean_prove"
            {
                item_args.insert("session".into(), Value::String(sess.to_string()));
            }
            let id = item.get("id").cloned().unwrap_or_else(|| json!(idx));
            let nocache = item.get("nocache").and_then(Value::as_bool).unwrap_or(false);
            normalized.push(Normalized {
                id,
                tool,
                args: Value::Object(item_args),
                nocache,
            });
        }

        let t0 = Instant::now();
        let mut results: Vec<Value> = Vec::with_capacity(normalized.len());

        if mode == "pipeline" {
            for item in &normalized {
                let res = self.call_tool(&item.tool, &item.args, compact, batch_timeout, item.nocache);
                let ok = res.ok;
                results.push(json!({
                    "id": item.id,
                    "tool": item.tool,
                    "ok": ok,
                    "cached": res.cached,
                    "wall_ms": round2(res.wall_ms),
                    "data": res.payload,
                }));
                if stop_on_error && !ok {
                    break;
                }
            }
        } else {
            let chunk_size = cfg.workers.max(1);
            for chunk in normalized.chunks(chunk_size) {
                let chunk_out: Vec<Value> = std::thread::scope(|scope| {
                    let handles: Vec<_> = chunk
                        .iter()
                        .map(|item| {
                            scope.spawn(move || {
                                let res = self.call_tool(
                                    &item.tool,
                                    &item.args,
                                    compact,
                                    batch_timeout,
                                    item.nocache,
                                );
                                json!({
                                    "id": item.id,
                                    "tool": item.tool,
                                    "ok": res.ok,
                                    "cached": res.cached,
                                    "wall_ms": round2(res.wall_ms),
                                    "data": res.payload,
                                })
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| {
                            h.join()
                                .unwrap_or_else(|_| json!({ "ok": false, "error": "Worker thread panicked" }))
                        })
                        .collect()
                });
                results.extend(chunk_out);
            }
        }

        let total_wall_ms = round2(t0.elapsed().as_secs_f64() * 1000.0);
        let succeeded = results
            .iter()
            .filter(|r| r.get("ok").and_then(Value::as_bool) == Some(true))
            .count();
        let failed = results.len() - succeeded;
        let cache_hits = results
            .iter()
            .filter(|r| r.get("cached").and_then(Value::as_bool) == Some(true))
            .count();

        Ok(json!({
            "ok": failed == 0,
            "mode": mode,
            "count": results.len(),
            "succeeded": succeeded,
            "failed": failed,
            "cache_hits": cache_hits,
            "total_wall_ms": total_wall_ms,
            "results": results,
        }))
    }

    fn stats(&self) -> Value {
        let cfg = self.current_config();
        let cache_entries = self.cache.lock().map(|c| c.len()).unwrap_or(0);
        let (calls, errors, hits, misses, p50_wall, avg_wall, avg_engine) =
            if let Ok(m) = self.metrics.lock() {
                let mut ws: Vec<f64> = m.wall_samples.iter().copied().collect();
                ws.sort_by(|a, b| a.total_cmp(b));
                let p50 = if ws.is_empty() {
                    0.0
                } else if ws.len() % 2 == 1 {
                    ws[ws.len() / 2]
                } else {
                    (ws[ws.len() / 2 - 1] + ws[ws.len() / 2]) / 2.0
                };
                let aw = if m.wall_samples.is_empty() {
                    0.0
                } else {
                    m.wall_samples.iter().sum::<f64>() / m.wall_samples.len() as f64
                };
                let ae = if m.engine_samples.is_empty() {
                    0.0
                } else {
                    m.engine_samples.iter().sum::<f64>() / m.engine_samples.len() as f64
                };
                (m.calls, m.errors, m.cache_hits, m.cache_misses, p50, aw, ae)
            } else {
                (0, 0, 0, 0, 0.0, 0.0, 0.0)
            };
        let lookup_total = hits + misses;
        let hit_rate = if lookup_total == 0 {
            0.0
        } else {
            ((hits as f64 / lookup_total as f64) * 1000.0).round() / 10.0
        };
        json!({
            "alive": true,
            "pid": std::process::id(),
            "mode": "native_rust_fast_mcp",
            "respawns": 0,
            "uptimeSec": round2(self.started_at.elapsed().as_secs_f64()),
            "workerCount": self.startup_workers,
            "configuredWorkers": cfg.workers,
            "toolCount": crate::tools::list_tools_json().len(),
            "calls": calls,
            "errors": errors,
            "cacheHits": hits,
            "cacheMisses": misses,
            "cacheEntries": cache_entries,
            "cacheMaxEntries": cfg.cache_max_entries,
            "cacheHitRate": hit_rate,
            "p50WallMs": round2(p50_wall),
            "avgWallMs": round2(avg_wall),
            "avgEngineMs": round2(avg_engine),
        })
    }

    fn bench(&self) -> Value {
        let cold = self.call_tool(
            "wolfram_eval",
            &json!({ "expression": "Integrate[Sin[x]^2, {x, 0, Pi}]", "include_pods": false }),
            Some(true),
            None,
            true,
        );
        let bench_expr = json!({ "expression": "Integrate[Cos[x]^2, {x, 0, Pi}]", "include_pods": false });
        let first = self.call_tool("wolfram_eval", &bench_expr, Some(true), None, false);
        let hit = self.call_tool("wolfram_eval", &bench_expr, Some(true), None, false);
        let bv64 = self.call_tool(
            "formal_verify",
            &json!({ "operation": "smt_bv", "bit_width": 64, "theorem": "(x + y) + z == x + (y + z)" }),
            Some(true),
            None,
            true,
        );
        let par = self
            .batch(&json!({
                "mode": "parallel",
                "compact": true,
                "calls": [
                    { "id": "int", "tool": "wolfram_eval", "args": { "expression": "Integrate[Exp[-x^2], {x, -Infinity, Infinity}]", "include_pods": false }, "nocache": true },
                    { "id": "bsm", "tool": "financial_actuarial", "operation": "option_pricing", "args": { "spot": 100, "strike": 100, "time": 1, "rate": 0.05, "volatility": 0.2 }, "nocache": true },
                    { "id": "chem", "tool": "bio_chem_math", "operation": "stoichiometry_balance", "args": { "equation": "KMnO4 + HCl -> KCl + MnCl2 + H2O + Cl2" }, "nocache": true },
                    { "id": "bv", "tool": "formal_verify", "operation": "smt_bv", "args": { "bit_width": 32, "theorem": "(x & y) + (x | y) == x + y" }, "nocache": true }
                ]
            }))
            .unwrap_or_else(|e| json!({ "ok": false, "error": e }));
        json!({
            "warm_eval": { "wall_ms": round2(cold.wall_ms), "engine_ms": cold.engine_ms, "exact": cold.payload.get("exact") },
            "cache_miss": { "wall_ms": round2(first.wall_ms), "exact": first.payload.get("exact") },
            "cache_hit": { "wall_ms": round2(hit.wall_ms), "cached": hit.cached },
            "bv64_assoc": {
                "wall_ms": round2(bv64.wall_ms),
                "engine_ms": bv64.engine_ms,
                "status": bv64.payload.get("result").and_then(|r| r.get("status")),
            },
            "parallel_4way": {
                "total_wall_ms": par.get("total_wall_ms"),
                "succeeded": par.get("succeeded"),
                "count": par.get("count"),
            },
        })
    }

    fn run_app_action(&self, args: &Value) -> Result<Value, String> {
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        match action {
            "bench" => {
                let b = self.bench();
                let mut snap = self.config_snapshot(None);
                snap["action_result"] = b;
                Ok(snap)
            }
            "clear_cache" => {
                let cleared = self.cache.lock().map(|mut c| c.clear()).unwrap_or(0);
                let mut snap = self.config_snapshot(None);
                snap["action_result"] = json!({ "cache_cleared": cleared });
                Ok(snap)
            }
            "probe_lean" => {
                let proj = args.get("project_dir").and_then(Value::as_str);
                Ok(self.config_snapshot(proj))
            }
            "reset_defaults" => self.reset_config(),
            "test_eval" => {
                let expr = args
                    .get("expression")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .unwrap_or("Integrate[Sin[x]^2, {x, 0, Pi}]");
                let res = match expr {
                    "__LIMIT_SINX__" => self.call_tool(
                        "calculus_limits_series",
                        &json!({ "operation": "limit", "expression": "Sin[x]/x", "variable": "x", "point": 0 }),
                        Some(true),
                        None,
                        true,
                    ),
                    "__BV64__" => self.call_tool(
                        "formal_verify",
                        &json!({ "operation": "smt_bv", "bit_width": 64, "theorem": "x * y == y * x" }),
                        Some(true),
                        None,
                        true,
                    ),
                    "__LEAN_AUTO__" => self.call_tool(
                        "lean_prove",
                        &json!({ "operation": "auto_prove", "goal": "∀ (P Q : Prop), P ∧ Q → Q ∧ P" }),
                        Some(true),
                        None,
                        true,
                    ),
                    other => self.call_tool(
                        "wolfram_eval",
                        &json!({ "expression": other, "include_pods": false }),
                        Some(true),
                        None,
                        true,
                    ),
                };
                let mut snap = self.config_snapshot(None);
                snap["action_result"] = merge_meta(res.payload, res.ok, res.cached, res.wall_ms);
                Ok(snap)
            }
            other => Err(format!("Unknown qm_app_action '{other}'.")),
        }
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn has_stateful_wolfram_syntax(expr: &str) -> bool {
    if expr.contains(":=") || expr.contains('%') || expr.contains("/.") {
        return true;
    }
    let bytes = expr.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'=' {
            let prev = if i > 0 { bytes[i - 1] } else { b' ' };
            let next = if i + 1 < bytes.len() { bytes[i + 1] } else { b' ' };
            if !matches!(prev, b'=' | b'!' | b'<' | b'>') && next != b'=' {
                return true;
            }
        }
    }
    false
}

fn should_cache_response(payload: &Value) -> bool {
    if payload.get("ok").and_then(Value::as_bool) == Some(false) {
        return false;
    }
    if payload
        .get("result")
        .and_then(|r| r.get("status"))
        .and_then(Value::as_str)
        == Some("UNKNOWN")
    {
        return false;
    }
    true
}

fn canonical_json(v: &Value) -> String {
    match v {
        Value::Object(map) => {
            let sorted: BTreeMap<&String, &Value> = map.iter().collect();
            let mut out = String::from("{");
            for (i, (k, val)) in sorted.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(k).unwrap_or_default());
                out.push(':');
                out.push_str(&canonical_json(val));
            }
            out.push('}');
            out
        }
        Value::Array(arr) => {
            let mut out = String::from("[");
            for (i, item) in arr.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&canonical_json(item));
            }
            out.push(']');
            out
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

fn compact_payload(payload: &Value, has_image: bool) -> Value {
    let Some(map) = payload.as_object() else {
        return payload.clone();
    };
    let mut out = Map::new();
    for &k in COMPACT_KEEP_KEYS {
        if let Some(v) = map.get(k) {
            if v.is_null() && k != "exact" && k != "result" {
                continue;
            }
            if k == "warnings" && v.as_array().is_some_and(Vec::is_empty) {
                continue;
            }
            out.insert(k.to_string(), v.clone());
        }
    }
    if has_image {
        out.insert("has_image".into(), Value::Bool(true));
        out.insert(
            "image_note".into(),
            Value::String("PNG generated; pass include_image: true on qm_call to forward inline ImageContent.".into()),
        );
    }
    Value::Object(out)
}

fn read_config_app_html() -> String {
    if let Ok(path) = std::env::var("QMATH_CONFIG_APP_HTML")
        && let Ok(html) = std::fs::read_to_string(&path)
        && !html.trim().is_empty()
    {
        return html;
    }
    CONFIG_APP_HTML.to_string()
}

pub fn fast_tools_json() -> Value {
    json!([
        {
            "name": "qm_eval",
            "description": "Fast Wolfram/CAS/LaTeX evaluation via native Rust QuantumMath-MCP (LRU cached, pods stripped by default).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "expression": { "type": "string", "description": "Math/Wolfram/LaTeX expression to evaluate." },
                    "session": { "type": "string", "description": "Optional named session (disables cache)." },
                    "pods": { "type": "boolean", "description": "Include Wolfram pods (default false)." },
                    "compact": { "type": "boolean", "description": "Strip redundant fields (default from config)." },
                    "timeout_ms": { "type": "number", "description": "Per-call deadline in ms (default from config)." },
                    "nocache": { "type": "boolean", "description": "Bypass LRU cache (default false)." }
                },
                "required": ["expression"]
            }
        },
        {
            "name": "qm_batch",
            "description": "Run up to 32 QuantumMath-MCP calls in one round-trip: parallel (multi-worker Rust pool) or stateful session pipeline.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "calls": {
                        "type": "array",
                        "description": "List of calls: { id?, tool, operation?, args?, nocache? }.",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "string" },
                                "tool": { "type": "string" },
                                "operation": { "type": "string" },
                                "args": { "type": "object" },
                                "nocache": { "type": "boolean" }
                            },
                            "required": ["tool"]
                        }
                    },
                    "mode": { "type": "string", "enum": ["parallel", "pipeline"], "description": "parallel (default) or sequential pipeline." },
                    "session": { "type": "string", "description": "Shared session name for pipeline mode." },
                    "stop_on_error": { "type": "boolean", "description": "Stop pipeline on first error (default false)." },
                    "compact": { "type": "boolean", "description": "Compact each result payload (default from config)." },
                    "timeout_ms": { "type": "number", "description": "Per-call deadline in ms." }
                },
                "required": ["calls"]
            }
        },
        {
            "name": "qm_call",
            "description": "Direct call to any of the 40 QuantumMath-MCP tools inside this single native Rust binary (LRU cache + optional inline PNG forwarding).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tool": { "type": "string", "description": "Underlying QuantumMath-MCP tool name (e.g. formal_verify, linear_algebra, lean_prove, math_plot)." },
                    "operation": { "type": "string", "description": "Operation name merged into args.operation if unset." },
                    "args": { "type": "object", "description": "Arguments passed to the underlying tool." },
                    "compact": { "type": "boolean", "description": "Strip redundant fields (default from config)." },
                    "include_image": { "type": "boolean", "description": "Forward inline PNG ImageContent (e.g. for math_plot, default false)." },
                    "timeout_ms": { "type": "number", "description": "Per-call deadline in ms." },
                    "nocache": { "type": "boolean", "description": "Bypass LRU cache (default false)." }
                },
                "required": ["tool"]
            }
        },
        {
            "name": "qm_status",
            "description": "Inspect native Rust QuantumMath Fast health, latency metrics, worker count, and cache stats. Optionally run live bench or clear cache.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "bench": { "type": "boolean", "description": "Run live fast-path benchmark (default false)." },
                    "clear_cache": { "type": "boolean", "description": "Clear LRU cache entries (default false)." }
                }
            }
        },
        {
            "name": "qm_config",
            "title": "QuantumMath MCP 配置",
            "description": "Open the interactive QuantumMath MCP service configuration & diagnostics page (runtime settings, LRU cache, Lean 4 / Lake toolchain, live benchmark, and quick expression sandbox).",
            "inputSchema": { "type": "object", "properties": {} },
            "_meta": {
                "ui": { "resourceUri": CONFIG_APP_URI },
                "com.google.antigravity/ui": {
                    "entrypoints": [
                        { "type": "aux_pane", "title": "QuantumMath MCP 配置" },
                        { "type": "global", "title": "QuantumMath MCP 配置" }
                    ]
                }
            }
        },
        {
            "name": "qm_app_get_config",
            "description": "App-only endpoint returning QuantumMath Fast configuration, stats, and Lean 4 toolchain status.",
            "inputSchema": { "type": "object", "properties": {} },
            "_meta": { "ui": { "visibility": ["app"] } }
        },
        {
            "name": "qm_app_save_config",
            "description": "App-only endpoint updating and persisting QuantumMath Fast runtime configuration.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "config": { "type": "object" }
                }
            },
            "_meta": { "ui": { "visibility": ["app"] } }
        },
        {
            "name": "qm_app_action",
            "description": "App-only endpoint running bench, clear_cache, probe_lean, reset_defaults, or test_eval.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["bench", "clear_cache", "probe_lean", "reset_defaults", "test_eval"] },
                    "expression": { "type": "string" },
                    "project_dir": { "type": "string" }
                },
                "required": ["action"]
            },
            "_meta": { "ui": { "visibility": ["app"] } }
        }
    ])
}

fn fast_resources_json() -> Value {
    let mut list = resources::list_resources_json().to_vec();
    list.push(json!({
        "uri": CONFIG_APP_URI,
        "name": "QuantumMath MCP 配置页",
        "description": "Interactive configuration, live telemetry, Lean 4 toolchain bridge, and quick eval sandbox for QuantumMath Fast MCP.",
        "mimeType": CONFIG_APP_MIME,
        "_meta": { "ui": { "prefersBorder": false } }
    }));
    Value::Array(list)
}

fn mcp_text_result(data: Value, is_error: bool, image_b64: Option<String>) -> Value {
    let text = serde_json::to_string(&data).unwrap_or_else(|_| "{\"ok\":false}".into());
    let mut content = vec![json!({ "type": "text", "text": text })];
    if let Some(b64) = image_b64 {
        content.push(json!({ "type": "image", "data": b64, "mimeType": "image/png" }));
    }
    json!({
        "content": content,
        "isError": is_error,
    })
}

fn mcp_app_result(summary_text: String, structured: Value, is_error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": summary_text }],
        "structuredContent": structured,
        "isError": is_error,
    })
}

fn merge_meta(mut payload: Value, ok: bool, cached: bool, wall_ms: f64) -> Value {
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("ok".into(), Value::Bool(ok));
        obj.insert("cached".into(), Value::Bool(cached));
        obj.insert("wall_ms".into(), json!(round2(wall_ms)));
        payload
    } else {
        json!({
            "ok": ok,
            "cached": cached,
            "wall_ms": round2(wall_ms),
            "result": payload,
        })
    }
}

fn handle_fast_tool_call(state: &FastMcpState, name: &str, raw_args: &Value) -> Value {
    let args = raw_args.as_object();
    match name {
        "qm_eval" => {
            let expr = args
                .and_then(|m| m.get("expression"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if expr.is_empty() {
                return mcp_text_result(json!({ "ok": false, "error": "expression is required." }), true, None);
            }
            let pods = args.and_then(|m| m.get("pods")).and_then(Value::as_bool).unwrap_or(false);
            let compact = args.and_then(|m| m.get("compact")).and_then(Value::as_bool);
            let nocache = args.and_then(|m| m.get("nocache")).and_then(Value::as_bool).unwrap_or(false);
            let timeout_ms = args.and_then(|m| m.get("timeout_ms")).and_then(Value::as_u64);
            let mut call_args = json!({ "expression": expr, "include_pods": pods });
            if let Some(sess) = args.and_then(|m| m.get("session")).and_then(Value::as_str)
                && !sess.trim().is_empty()
            {
                call_args["session"] = Value::String(sess.to_string());
            }
            if let Some(t) = timeout_ms {
                call_args["timeout_ms"] = json!(t);
            }
            let res = state.call_tool("wolfram_eval", &call_args, compact, timeout_ms, nocache);
            mcp_text_result(merge_meta(res.payload, res.ok, res.cached, res.wall_ms), !res.ok, None)
        }
        "qm_batch" => match state.batch(raw_args) {
            Ok(val) => {
                let is_err = val.get("ok").and_then(Value::as_bool) != Some(true);
                mcp_text_result(val, is_err, None)
            }
            Err(e) => mcp_text_result(json!({ "ok": false, "error": e }), true, None),
        },
        "qm_call" => {
            let tool = args
                .and_then(|m| m.get("tool"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if tool.is_empty() {
                return mcp_text_result(json!({ "ok": false, "error": "tool is required." }), true, None);
            }
            let mut tool_args = args
                .and_then(|m| m.get("args"))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            if let Some(op) = args.and_then(|m| m.get("operation")).and_then(Value::as_str)
                && !tool_args.contains_key("operation")
            {
                tool_args.insert("operation".into(), Value::String(op.to_string()));
            }
            let timeout_ms = args.and_then(|m| m.get("timeout_ms")).and_then(Value::as_u64);
            if let Some(t) = timeout_ms
                && !tool_args.contains_key("timeout_ms")
            {
                tool_args.insert("timeout_ms".into(), json!(t));
            }
            let compact = args.and_then(|m| m.get("compact")).and_then(Value::as_bool);
            let nocache = args.and_then(|m| m.get("nocache")).and_then(Value::as_bool).unwrap_or(false);
            let include_image = args.and_then(|m| m.get("include_image")).and_then(Value::as_bool).unwrap_or(false);
            let res = state.call_tool(tool, &Value::Object(tool_args), compact, timeout_ms, nocache);
            let img = if include_image { res.image_b64 } else { None };
            mcp_text_result(merge_meta(res.payload, res.ok, res.cached, res.wall_ms), !res.ok, img)
        }
        "qm_status" => {
            let mut out = json!({ "ok": true });
            if args.and_then(|m| m.get("clear_cache")).and_then(Value::as_bool) == Some(true) {
                let cleared = state.cache.lock().map(|mut c| c.clear()).unwrap_or(0);
                out["cache_cleared"] = json!(cleared);
            }
            if args.and_then(|m| m.get("bench")).and_then(Value::as_bool) == Some(true) {
                out["bench"] = state.bench();
            }
            out["stats"] = state.stats();
            mcp_text_result(out, false, None)
        }
        "qm_config" | "qm_app_get_config" => {
            let snap = state.config_snapshot(None);
            let cfg = &snap["config"];
            let summary = json!({
                "ok": true,
                "message": "Opened QuantumMath MCP configuration page.",
                "workers": cfg["workers"],
                "default_timeout_ms": cfg["default_timeout_ms"],
                "cache_max_entries": cfg["cache_max_entries"],
                "compact_default": cfg["compact_default"],
                "lean_available": snap["lean_status"]["lean_available"],
            });
            mcp_app_result(summary.to_string(), snap, false)
        }
        "qm_app_save_config" => {
            let patch = args.and_then(|m| m.get("config")).unwrap_or(raw_args);
            match state.save_config(patch) {
                Ok(snap) => mcp_app_result(
                    json!({ "ok": true, "saved": true, "persisted": snap["persisted"] }).to_string(),
                    snap,
                    false,
                ),
                Err(e) => mcp_app_result(
                    json!({ "ok": false, "error": e }).to_string(),
                    json!({ "ok": false, "error": e }),
                    true,
                ),
            }
        }
        "qm_app_action" => match state.run_app_action(raw_args) {
            Ok(snap) => mcp_app_result(
                json!({ "ok": true, "action": args.and_then(|m| m.get("action")) }).to_string(),
                snap,
                false,
            ),
            Err(e) => mcp_app_result(
                json!({ "ok": false, "error": e }).to_string(),
                json!({ "ok": false, "error": e }),
                true,
            ),
        },
        other => mcp_text_result(json!({ "ok": false, "error": format!("Unknown tool: {other}") }), true, None),
    }
}

pub fn handle_fast_jsonrpc_payload(state: &FastMcpState, payload: &Value) -> Option<Value> {
    match payload {
        Value::Array(items) => {
            if items.is_empty() {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32600, "message": "Invalid Request: empty batch array" }
                }));
            }
            let responses: Vec<Value> = items
                .iter()
                .filter_map(|item| handle_fast_jsonrpc(state, item))
                .collect();
            if responses.is_empty() {
                None
            } else {
                Some(Value::Array(responses))
            }
        }
        other => handle_fast_jsonrpc(state, other),
    }
}

fn handle_fast_jsonrpc(state: &FastMcpState, req: &Value) -> Option<Value> {
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let id = req.get("id").cloned()?;
    if method.starts_with("notifications/") {
        return None;
    }
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    let resp = match method {
        "initialize" => {
            let client_ver = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(SUPPORTED_PROTOCOL_VERSION);
            let negotiated = match client_ver {
                "2025-06-18" | "2025-03-26" | "2024-11-05" => client_ver,
                _ => SUPPORTED_PROTOCOL_VERSION,
            };
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": negotiated,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "resources": { "subscribe": false, "listChanged": false },
                        "prompts": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": FAST_SERVER_NAME,
                        "version": FAST_SERVER_VERSION
                    },
                    "instructions": "QuantumMath Fast (native Rust --fast-mcp): compact tools (`qm_eval`, `qm_batch`, `qm_call`, `qm_status`, and interactive `qm_config` MCP App configuration page) exposing all 40 pure-Rust math, CAS, formal verification, Lean 4 (37 tactics + Lake/Mathlib bridge), AI/DL/RL/Causal/NN-Verify, and cross-domain engines inside one low-memory process."
                }
            })
        }
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": fast_tools_json() }
        }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let tool_args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": handle_fast_tool_call(state, name, &tool_args)
            })
        }
        "resources/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "resources": fast_resources_json() }
        }),
        "resources/templates/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "resourceTemplates": resources::list_resource_templates_json() }
        }),
        "resources/read" => {
            let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
            if uri == CONFIG_APP_URI {
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "contents": [{
                            "uri": CONFIG_APP_URI,
                            "mimeType": CONFIG_APP_MIME,
                            "text": read_config_app_html(),
                            "_meta": { "ui": { "prefersBorder": false } }
                        }]
                    }
                })
            } else {
                match resources::read_resource(&state.kernel, uri) {
                    Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                    Err(msg) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": msg }
                    }),
                }
            }
        }
        "prompts/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "prompts": prompts::list_prompts_json() }
        }),
        "prompts/get" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let pargs = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match prompts::get_prompt(name, &pargs) {
                Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
                Err(msg) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32602, "message": msg }
                }),
            }
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: '{method}'") }
        }),
    };
    Some(resp)
}

fn write_stdio_json(stdout: &Arc<Mutex<io::Stdout>>, value: &Value) {
    if let Ok(serialized) = serde_json::to_string(value)
        && let Ok(mut out) = stdout.lock()
    {
        let _ = writeln!(out, "{serialized}");
        let _ = out.flush();
    }
}

pub fn run_fast_stdio_server(state: Arc<FastMcpState>) {
    let worker_count = state.startup_workers();
    let stdout = Arc::new(Mutex::new(io::stdout()));
    let (tx, rx) = mpsc::channel::<Value>();
    let rx = Arc::new(Mutex::new(rx));

    let mut workers = Vec::with_capacity(worker_count);
    for _ in 0..worker_count {
        let st = Arc::clone(&state);
        let out = Arc::clone(&stdout);
        let rx_clone = Arc::clone(&rx);
        workers.push(std::thread::spawn(move || {
            loop {
                let job = {
                    let guard = match rx_clone.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    guard.recv()
                };
                match job {
                    Ok(req) => {
                        if let Some(resp) = handle_fast_jsonrpc_payload(&st, &req) {
                            write_stdio_json(&out, &resp);
                        }
                    }
                    Err(_) => break,
                }
            }
        }));
    }

    let stdin = io::stdin();
    let reader = BufReader::new(stdin.lock());
    for line in reader.lines() {
        let Ok(raw) = line else { break };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => {
                let is_tool_call = req
                    .get("method")
                    .and_then(Value::as_str)
                    .is_some_and(|m| m == "tools/call");
                if req.is_array() || is_tool_call {
                    if tx.send(req).is_err() {
                        break;
                    }
                } else if let Some(resp) = handle_fast_jsonrpc_payload(&state, &req) {
                    write_stdio_json(&stdout, &resp);
                }
            }
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("JSON parse error: {e}") }
                });
                write_stdio_json(&stdout, &err);
            }
        }
    }

    drop(tx);
    for w in workers {
        let _ = w.join();
    }
}
