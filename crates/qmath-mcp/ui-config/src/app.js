import { App, applyDocumentTheme, applyHostStyleVariables } from '@modelcontextprotocol/ext-apps'

const $ = (id) => document.getElementById(id)

let toastTimer = null
function toast(msg, kind = 'ok') {
  const el = $('toast')
  el.textContent = msg
  el.className = `toast show ${kind}`
  if (toastTimer) clearTimeout(toastTimer)
  toastTimer = setTimeout(() => {
    el.className = 'toast'
  }, 3600)
}

function setPill(id, label, available, detail) {
  const el = $(id)
  el.className = `badge ${available ? 'badge-ok' : 'badge-warn'}`
  el.textContent = `${label}: ${available ? (detail || '已就绪') : '未安装'}`
}

function renderData(data) {
  if (!data || typeof data !== 'object') return
  const stats = data.stats || {}
  const cfg = data.config || {}
  const lean = data.lean_status || {}

  const badge = $('status-badge')
  badge.className = 'badge badge-ok'
  badge.innerHTML = '<span class="dot"></span>运行中 · 原生 Rust --fast-mcp'

  $('st-pid').textContent = stats.pid ?? '-'
  $('st-tools').textContent = stats.toolCount != null ? `${stats.toolCount} 引擎` : '-'
  $('st-workers').textContent =
    stats.configuredWorkers != null && stats.workerCount != null && stats.configuredWorkers !== stats.workerCount
      ? `${stats.configuredWorkers} (监听 ${stats.workerCount})`
      : String(stats.configuredWorkers ?? stats.workerCount ?? '-')
  $('st-calls').textContent = `${stats.calls ?? 0} / ${stats.errors ?? 0}`
  $('st-lat').textContent = `${stats.p50WallMs ?? 0} / ${stats.avgWallMs ?? 0} ms`
  $('st-cache').textContent = `${stats.cacheEntries ?? 0}/${stats.cacheMaxEntries ?? 0} (${stats.cacheHitRate ?? 0}%)`

  if (cfg.workers != null) $('cfg-workers').value = String(cfg.workers)
  if (cfg.default_timeout_ms != null) $('cfg-timeout').value = String(cfg.default_timeout_ms)
  if (cfg.cache_max_entries != null) $('cfg-cache-max').value = String(cfg.cache_max_entries)
  if (cfg.cache_ttl_ms != null) $('cfg-cache-ttl').value = String(cfg.cache_ttl_ms)
  if (typeof cfg.compact_default === 'boolean') $('cfg-compact').checked = cfg.compact_default
  if (typeof cfg.lean_bin === 'string') $('cfg-lean-bin').value = cfg.lean_bin
  if (typeof cfg.lake_bin === 'string') $('cfg-lake-bin').value = cfg.lake_bin
  if (typeof cfg.elan_bin === 'string') $('cfg-elan-bin').value = cfg.elan_bin
  if (typeof cfg.default_project_dir === 'string') $('cfg-project-dir').value = cfg.default_project_dir

  const pathLine = data.config_path
    ? `配置文件：${data.config_path}${data.persisted ? '（已持久化）' : '（保存后自动创建）'}`
    : '配置文件：未指定 --data-dir（仅当前进程内存生效）'
  $('cfg-path').textContent = pathLine

  const leanVer = (lean.lean_version || '').split('\n')[0] || ''
  const lakeVer = (lean.lake_version || '').split('\n')[0] || ''
  const elanVer = (lean.elan_version || '').split('\n')[0] || ''
  setPill('pill-lean', 'lean', Boolean(lean.lean_available), leanVer || lean.lean_path)
  setPill('pill-lake', 'lake', Boolean(lean.lake_available), lakeVer || lean.lake_path)
  setPill('pill-elan', 'elan', Boolean(lean.elan_available), elanVer || lean.elan_path)

  const leanHint = $('lean-hint')
  if (!lean.lean_available) {
    const winCmd = lean.install_guide?.windows_winget || 'winget install --id Leanprover.elan'
    leanHint.textContent =
      `当前未检测到外部官方 Lean 4 工具链；内置纯 Rust Lean 4 内核（37 策略）已就绪。\n如需启用外部 lake env lean / Mathlib 双检，可在 PowerShell 执行：\n${winCmd}`
    leanHint.className = 'output'
  } else {
    const proj = lean.project
    const parts = [
      `lean: ${lean.lean_path || '-'}`,
      lean.lake_path ? `lake: ${lean.lake_path}` : null,
      proj ? `默认工程: ${proj.path} (is_lake_project=${proj.is_lake_project}, mathlib_present=${proj.mathlib_present})` : null,
    ].filter(Boolean)
    leanHint.textContent = parts.join('\n')
    leanHint.className = 'output'
  }
}

function readConfigForm() {
  return {
    workers: Number($('cfg-workers').value),
    default_timeout_ms: Number($('cfg-timeout').value),
    cache_max_entries: Number($('cfg-cache-max').value),
    cache_ttl_ms: Number($('cfg-cache-ttl').value),
    compact_default: Boolean($('cfg-compact').checked),
    lean_bin: $('cfg-lean-bin').value.trim(),
    lake_bin: $('cfg-lake-bin').value.trim(),
    elan_bin: $('cfg-elan-bin').value.trim(),
    default_project_dir: $('cfg-project-dir').value.trim(),
  }
}

function applyTheme(ctx) {
  if (!ctx) return
  if (ctx.theme) {
    applyDocumentTheme(ctx.theme)
    document.documentElement.setAttribute('data-theme', ctx.theme)
  }
  if (ctx.styles?.variables) {
    applyHostStyleVariables(ctx.styles.variables)
  }
}

const app = new App({ name: 'QuantumMath MCP Config', version: '1.2.0' }, {})

async function invokeAppTool(name, args = {}) {
  const res = await app.callServerTool({ name, arguments: args })
  if (res?.isError) {
    const msg = res?.structuredContent?.error || res?.content?.[0]?.text || '调用失败'
    throw new Error(msg)
  }
  return res?.structuredContent || JSON.parse(res?.content?.[0]?.text || '{}')
}

async function refreshConfig(silent = false) {
  try {
    const data = await invokeAppTool('qm_app_get_config', {})
    renderData(data)
    if (!silent) toast('已刷新服务状态与配置。', 'ok')
  } catch (err) {
    $('status-badge').className = 'badge badge-err'
    $('status-badge').innerHTML = '<span class="dot"></span>连接异常'
    if (!silent) toast(`刷新失败：${err.message}`, 'err')
  }
}

async function runWithBusy(btnId, fn) {
  const btn = $(btnId)
  btn.disabled = true
  try {
    await fn()
  } catch (err) {
    toast(err.message || String(err), 'err')
  } finally {
    btn.disabled = false
  }
}

// Register handlers BEFORE app.connect() so initial tool result is never missed.
app.ontoolinput = () => {}
app.ontoolresult = (result) => {
  const sc = result?.structuredContent
  if (sc) renderData(sc)
}
app.onhostcontextchanged = (ctx) => applyTheme(ctx)

function bindEvents() {
  $('btn-refresh').addEventListener('click', () => runWithBusy('btn-refresh', () => refreshConfig(false)))

  $('btn-save').addEventListener('click', () =>
    runWithBusy('btn-save', async () => {
      const data = await invokeAppTool('qm_app_save_config', { config: readConfigForm() })
      renderData(data)
      const note = data.workers_restart_note ? `（${data.workers_restart_note}）` : ''
      toast(`配置已保存并生效${note}`, 'ok')
    }),
  )

  $('btn-reset').addEventListener('click', () =>
    runWithBusy('btn-reset', async () => {
      const data = await invokeAppTool('qm_app_action', { action: 'reset_defaults' })
      renderData(data)
      toast('已恢复默认配置。', 'ok')
    }),
  )

  $('btn-bench').addEventListener('click', () =>
    runWithBusy('btn-bench', async () => {
      const data = await invokeAppTool('qm_app_action', { action: 'bench' })
      renderData(data)
      const b = data.action_result || {}
      const out = $('bench-out')
      out.textContent = JSON.stringify(b, null, 2)
      out.className = 'output'
      toast('实时测速完成。', 'ok')
    }),
  )

  $('btn-clear-cache').addEventListener('click', () =>
    runWithBusy('btn-clear-cache', async () => {
      const data = await invokeAppTool('qm_app_action', { action: 'clear_cache' })
      renderData(data)
      const cleared = data.action_result?.cache_cleared ?? 0
      toast(`已清空 ${cleared} 条 LRU 缓存。`, 'ok')
    }),
  )

  $('btn-probe-lean').addEventListener('click', () =>
    runWithBusy('btn-probe-lean', async () => {
      const data = await invokeAppTool('qm_app_action', {
        action: 'probe_lean',
        project_dir: $('cfg-project-dir').value.trim(),
      })
      renderData(data)
      toast(data.lean_status?.lean_available ? '已检测到 Lean 4 工具链。' : '未检测到外部 Lean 4（内置核已就绪）。', 'ok')
    }),
  )

  $('btn-eval').addEventListener('click', () =>
    runWithBusy('btn-eval', async () => {
      const expr = $('sandbox-expr').value.trim()
      if (!expr) return
      const data = await invokeAppTool('qm_app_action', { action: 'test_eval', expression: expr })
      renderData(data)
      const out = $('sandbox-out')
      out.textContent = JSON.stringify(data.action_result, null, 2)
      out.className = 'output'
      toast('快速验算完成。', 'ok')
    }),
  )

  document.querySelectorAll('.preset').forEach((btn) => {
    btn.addEventListener('click', () => {
      $('sandbox-expr').value = btn.dataset.expr || ''
      $('btn-eval').click()
    })
  })
}

bindEvents()

;(async () => {
  try {
    await app.connect()
    applyTheme(app.getHostContext())
    await refreshConfig(true)
  } catch (err) {
    $('status-badge').className = 'badge badge-err'
    $('status-badge').innerHTML = '<span class="dot"></span>宿主未连接'
    toast(`MCP App 初始化失败：${err.message}`, 'err')
  }
})()
