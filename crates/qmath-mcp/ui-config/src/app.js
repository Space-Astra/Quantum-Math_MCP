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
  }, 4500)
}

function setBadge(id, cls, text) {
  const el = $(id)
  if (!el) return
  el.className = `badge ${cls}`
  el.textContent = text
}

function setPill(id, label, available, detail) {
  setBadge(id, available ? 'badge-ok' : 'badge-warn', `${label}: ${available ? (detail || '已就绪') : '未安装'}`)
}

function renderPathChecks(checks) {
  if (!checks || typeof checks !== 'object') return
  const bp = checks.binary_path || {}
  setBadge('chk-binary-path', bp.is_file ? 'badge-ok' : 'badge-err', bp.is_file ? '✓ 有效文件' : '✗ 不存在')

  const dd = checks.data_dir || {}
  setBadge(
    'chk-data-dir',
    dd.is_dir ? 'badge-ok' : 'badge-warn',
    dd.is_dir ? '✓ 目录存在' : (dd.effective ? '保存后自动创建' : '未指定 --data-dir'),
  )

  const pd = checks.plot_output_dir || {}
  setBadge(
    'chk-plot-dir',
    pd.is_dir ? 'badge-ok' : 'badge-info',
    pd.is_dir ? '✓ 目录存在' : `默认 / 待创建: ${pd.effective || 'plots_output'}`,
  )

  for (const [key, id] of [['lean_bin', 'chk-lean-bin'], ['lake_bin', 'chk-lake-bin'], ['elan_bin', 'chk-elan-bin']]) {
    const info = checks[key] || {}
    if (!info.configured) setBadge(id, 'badge-info', '自动探测')
    else setBadge(id, info.is_file ? 'badge-ok' : 'badge-err', info.is_file ? '✓ 有效文件' : '✗ 不存在')
  }

  const pr = checks.default_project_dir || {}
  if (!pr.configured) setBadge('chk-project-dir', 'badge-info', '未设置')
  else if (pr.is_lake_project) setBadge('chk-project-dir', 'badge-ok', '✓ Lake 工程')
  else if (pr.is_dir) setBadge('chk-project-dir', 'badge-warn', '目录存在（无 lakefile）')
  else setBadge('chk-project-dir', 'badge-err', '✗ 目录不存在')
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

  if (typeof cfg.binary_path === 'string') $('cfg-binary-path').value = cfg.binary_path
  if (typeof cfg.data_dir === 'string') $('cfg-data-dir').value = cfg.data_dir
  if (typeof cfg.plot_output_dir === 'string') $('cfg-plot-dir').value = cfg.plot_output_dir
  if (cfg.workers != null) $('cfg-workers').value = String(cfg.workers)
  if (cfg.default_timeout_ms != null) $('cfg-timeout').value = String(cfg.default_timeout_ms)
  if (cfg.cache_max_entries != null) $('cfg-cache-max').value = String(cfg.cache_max_entries)
  if (cfg.cache_ttl_ms != null) $('cfg-cache-ttl').value = String(cfg.cache_ttl_ms)
  if (typeof cfg.compact_default === 'boolean') $('cfg-compact').checked = cfg.compact_default
  if (typeof cfg.lean_bin === 'string') $('cfg-lean-bin').value = cfg.lean_bin
  if (typeof cfg.lake_bin === 'string') $('cfg-lake-bin').value = cfg.lake_bin
  if (typeof cfg.elan_bin === 'string') $('cfg-elan-bin').value = cfg.elan_bin
  if (typeof cfg.default_project_dir === 'string') $('cfg-project-dir').value = cfg.default_project_dir

  renderPathChecks(data.path_checks)

  $('cfg-path').textContent = data.config_path
    ? `配置文件：${data.config_path}${data.persisted ? '（已持久化）' : '（保存后自动创建）'}`
    : '配置文件：未指定 --data-dir（仅当前进程内存生效）'
  $('mcp-cfg-path').textContent = data.mcp_config_path
    ? `插件 mcp_config.json：${data.mcp_config_path}`
    : '插件 mcp_config.json：未检测到 --plugin-root（仅保存 fast_config.json）'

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
    binary_path: $('cfg-binary-path').value.trim(),
    data_dir: $('cfg-data-dir').value.trim(),
    plot_output_dir: $('cfg-plot-dir').value.trim(),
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

const app = new App({ name: 'QuantumMath MCP Config', version: '1.2.1' }, {})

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

// --- In-app file/directory picker modal (powered by qm_app_action browse_fs) ---
const fsState = { targetId: '', kind: 'file', filterExt: '', currentPath: '', parentPath: null }

function formatBytes(n) {
  if (!Number.isFinite(n) || n <= 0) return ''
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`
  return `${(n / (1024 * 1024)).toFixed(1)} MB`
}

async function loadFsDir(path) {
  const listEl = $('fs-list')
  listEl.innerHTML = '<div class="meta-line" style="padding:8px">加载中…</div>'
  try {
    const data = await invokeAppTool('qm_app_action', {
      action: 'browse_fs',
      path: path || '',
      kind: fsState.kind,
      filter_ext: fsState.filterExt || '',
    })
    const res = data.action_result || {}
    fsState.currentPath = res.current_path || ''
    fsState.parentPath = res.parent_path || null
    $('fs-cur').value = fsState.currentPath
    $('fs-up').disabled = !fsState.parentPath && !fsState.currentPath
    $('fs-select-dir').style.display = fsState.kind === 'dir' ? 'inline-flex' : 'none'
    $('fs-select-dir').disabled = !fsState.currentPath
    $('fs-hint').textContent =
      fsState.kind === 'dir'
        ? '点击文件夹进入；点击「选择当前目录」确认。'
        : `点击文件直接选中${fsState.filterExt ? `（筛选 ${fsState.filterExt}）` : ''}。`

    const drivesEl = $('fs-drives')
    drivesEl.innerHTML = ''
    for (const d of res.drives || []) {
      const btn = document.createElement('button')
      btn.type = 'button'
      btn.className = 'preset'
      btn.textContent = d
      btn.addEventListener('click', () => loadFsDir(d))
      drivesEl.appendChild(btn)
    }

    listEl.innerHTML = ''
    const entries = res.entries || []
    if (!entries.length) {
      const empty = document.createElement('div')
      empty.className = 'meta-line'
      empty.style.padding = '10px'
      empty.textContent = '当前目录下无匹配项。'
      listEl.appendChild(empty)
      return
    }
    for (const item of entries) {
      const btn = document.createElement('button')
      btn.type = 'button'
      btn.className = 'fs-item'
      const left = document.createElement('span')
      left.textContent = `${item.is_dir ? '[目录] ' : ''}${item.name}`
      const right = document.createElement('span')
      right.className = 'sz'
      right.textContent = item.is_dir ? '' : formatBytes(item.size)
      btn.appendChild(left)
      btn.appendChild(right)
      btn.addEventListener('click', () => {
        if (item.is_dir) {
          loadFsDir(item.path)
        } else {
          $(fsState.targetId).value = item.path
          closeFsModal()
          toast(`已选择：${item.path}（点击「保存并应用」生效）`, 'ok')
        }
      })
      listEl.appendChild(btn)
    }
  } catch (err) {
    listEl.innerHTML = ''
    const errDiv = document.createElement('div')
    errDiv.className = 'meta-line'
    errDiv.style.padding = '10px'
    errDiv.textContent = `读取失败：${err.message}`
    listEl.appendChild(errDiv)
  }
}

function openFsModal(targetId, kind, filterExt, title) {
  fsState.targetId = targetId
  fsState.kind = kind || 'file'
  fsState.filterExt = filterExt || ''
  $('fs-title').textContent = title || (kind === 'dir' ? '选择目录' : '选择文件')
  $('fs-modal').className = 'modal-backdrop show'
  const seed = $(targetId).value.trim()
  loadFsDir(seed)
}

function closeFsModal() {
  $('fs-modal').className = 'modal-backdrop'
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
      const syncTag = data.mcp_config_updated ? '，已同步写入 mcp_config.json' : ''
      toast(`配置已保存${syncTag}${note}`, 'ok')
    }),
  )

  $('btn-reset').addEventListener('click', () =>
    runWithBusy('btn-reset', async () => {
      const data = await invokeAppTool('qm_app_action', { action: 'reset_defaults' })
      renderData(data)
      toast('已恢复默认配置并同步。', 'ok')
    }),
  )

  $('btn-data-default').addEventListener('click', () => {
    $('cfg-data-dir').value = ''
    toast('已重置为默认 ${PLUGIN_DATA}（点击「保存并应用」生效）', 'ok')
  })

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

  document.querySelectorAll('[data-browse]').forEach((btn) => {
    btn.addEventListener('click', () => {
      openFsModal(btn.dataset.browse, btn.dataset.kind, btn.dataset.ext, btn.dataset.title)
    })
  })

  $('fs-close').addEventListener('click', closeFsModal)
  $('fs-modal').addEventListener('click', (e) => {
    if (e.target === $('fs-modal')) closeFsModal()
  })
  $('fs-up').addEventListener('click', () => loadFsDir(fsState.parentPath || ''))
  $('fs-go').addEventListener('click', () => loadFsDir($('fs-cur').value.trim()))
  $('fs-cur').addEventListener('keydown', (e) => {
    if (e.key === 'Enter') loadFsDir($('fs-cur').value.trim())
  })
  $('fs-select-dir').addEventListener('click', () => {
    if (!fsState.currentPath) return
    $(fsState.targetId).value = fsState.currentPath
    closeFsModal()
    toast(`已选择目录：${fsState.currentPath}（点击「保存并应用」生效）`, 'ok')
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
