import { build } from 'esbuild'
import { writeFileSync, statSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = dirname(fileURLToPath(import.meta.url))
const entry = resolve(__dirname, 'src/app.js')
const outHtml = resolve(__dirname, '../src/config_app.html')

const result = await build({
  entryPoints: [entry],
  bundle: true,
  format: 'iife',
  minify: true,
  target: ['es2020'],
  write: false,
})

const bundledJs = result.outputFiles[0].text
const safeJs = bundledJs.replace(/<\/script/gi, '<\\/script')

const css = `
:root {
  color-scheme: light dark;
  --bg-primary: var(--color-background-primary, #f6f7f9);
  --bg-card: var(--color-background-secondary, #ffffff);
  --bg-subtle: var(--color-background-tertiary, #eef1f5);
  --bg-info: var(--color-background-info, #e8f1ff);
  --bg-success: var(--color-background-success, #e7f6ec);
  --bg-warning: var(--color-background-warning, #fff6e0);
  --bg-danger: var(--color-background-danger, #fdecec);
  --fg-primary: var(--color-text-primary, #171a1f);
  --fg-secondary: var(--color-text-secondary, #525c6b);
  --fg-tertiary: var(--color-text-tertiary, #7a8596);
  --fg-info: var(--color-text-info, #1a56db);
  --fg-success: var(--color-text-success, #16794b);
  --fg-warning: var(--color-text-warning, #9a6700);
  --fg-danger: var(--color-text-danger, #b42318);
  --border: var(--color-border-primary, rgba(15, 23, 42, 0.12));
  --border-subtle: var(--color-border-secondary, rgba(15, 23, 42, 0.08));
  --accent: var(--color-ring-info, #2563eb);
  --font: var(--font-sans, -apple-system, BlinkMacSystemFont, "Segoe UI", "Microsoft YaHei", system-ui, sans-serif);
  --mono: ui-monospace, SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace;
}
[data-theme="dark"] {
  --bg-primary: var(--color-background-primary, #111318);
  --bg-card: var(--color-background-secondary, #191d24);
  --bg-subtle: var(--color-background-tertiary, #222731);
  --bg-info: var(--color-background-info, rgba(37, 99, 235, 0.18));
  --bg-success: var(--color-background-success, rgba(22, 163, 74, 0.18));
  --bg-warning: var(--color-background-warning, rgba(217, 119, 6, 0.18));
  --bg-danger: var(--color-background-danger, rgba(220, 38, 38, 0.18));
  --fg-primary: var(--color-text-primary, #f1f5f9);
  --fg-secondary: var(--color-text-secondary, #a7b1c2);
  --fg-tertiary: var(--color-text-tertiary, #7f8a9c);
  --fg-info: var(--color-text-info, #60a5fa);
  --fg-success: var(--color-text-success, #4ade80);
  --fg-warning: var(--color-text-warning, #fbbf24);
  --fg-danger: var(--color-text-danger, #f87171);
  --border: var(--color-border-primary, rgba(255, 255, 255, 0.12));
  --border-subtle: var(--color-border-secondary, rgba(255, 255, 255, 0.07));
}
* { box-sizing: border-box; }
html, body {
  margin: 0;
  padding: 0;
  background: var(--bg-primary);
  color: var(--fg-primary);
  font-family: var(--font);
  font-size: 13px;
  line-height: 1.5;
  -webkit-font-smoothing: antialiased;
}
.wrap {
  max-width: 940px;
  margin: 0 auto;
  padding: 16px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}
.hero {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  padding: 14px 16px;
  background: var(--bg-card);
  border: 1px solid var(--border);
  border-radius: 12px;
}
.hero-title { display: flex; align-items: center; gap: 10px; }
.logo {
  width: 34px;
  height: 34px;
  border-radius: 9px;
  background: linear-gradient(135deg, #2563eb, #7c3aed);
  color: #fff;
  display: grid;
  place-items: center;
  font-weight: 700;
  font-size: 15px;
  flex-shrink: 0;
}
.hero h1 { margin: 0; font-size: 16px; font-weight: 650; letter-spacing: -0.01em; }
.hero .sub { color: var(--fg-secondary); font-size: 12px; margin-top: 2px; }
.badge {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 9px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 550;
  border: 1px solid transparent;
  white-space: nowrap;
}
.badge-ok { background: var(--bg-success); color: var(--fg-success); border-color: color-mix(in srgb, var(--fg-success) 25%, transparent); }
.badge-warn { background: var(--bg-warning); color: var(--fg-warning); border-color: color-mix(in srgb, var(--fg-warning) 25%, transparent); }
.badge-err { background: var(--bg-danger); color: var(--fg-danger); border-color: color-mix(in srgb, var(--fg-danger) 25%, transparent); }
.badge-info { background: var(--bg-info); color: var(--fg-info); border-color: color-mix(in srgb, var(--fg-info) 25%, transparent); }
.dot { width: 7px; height: 7px; border-radius: 50%; background: currentColor; }
.card {
  background: var(--bg-card);
  border: 1px solid var(--border);
  border-radius: 12px;
  padding: 14px 16px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.card-head { display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap; }
.card-head h2 { margin: 0; font-size: 14px; font-weight: 650; }
.stats-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(128px, 1fr)); gap: 8px; }
.stat {
  background: var(--bg-subtle);
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  padding: 9px 11px;
}
.stat .k { color: var(--fg-secondary); font-size: 11px; }
.stat .v { font-size: 16px; font-weight: 650; margin-top: 2px; font-variant-numeric: tabular-nums; }
.stat .v.mono { font-family: var(--mono); font-size: 13px; }
.form-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 12px; }
.field { display: flex; flex-direction: column; gap: 4px; }
.field.full { grid-column: 1 / -1; }
.label-row { display: flex; align-items: center; justify-content: space-between; gap: 8px; flex-wrap: wrap; }
.field label { font-size: 12px; font-weight: 550; color: var(--fg-secondary); }
.field .hint { font-size: 11px; color: var(--fg-tertiary); }
.path-row { display: flex; align-items: center; gap: 6px; }
.path-row input { flex: 1; min-width: 0; }
.path-row button { flex-shrink: 0; padding: 6px 10px; }
input[type="text"], input[type="number"], textarea {
  width: 100%;
  padding: 7px 10px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--bg-primary);
  color: var(--fg-primary);
  font-family: var(--mono);
  font-size: 12px;
  outline: none;
  transition: border-color 0.15s ease, box-shadow 0.15s ease;
}
input:focus, textarea:focus {
  border-color: var(--accent);
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 22%, transparent);
}
.switch-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 9px 11px;
  background: var(--bg-subtle);
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  grid-column: 1 / -1;
}
.switch-row label { font-weight: 550; color: var(--fg-primary); cursor: pointer; }
.switch-row small { display: block; color: var(--fg-secondary); font-size: 11px; font-weight: 400; }
.switch { width: 18px; height: 18px; accent-color: var(--accent); cursor: pointer; }
.btn-row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
button {
  appearance: none;
  border: 1px solid var(--border);
  background: var(--bg-subtle);
  color: var(--fg-primary);
  padding: 6px 12px;
  border-radius: 8px;
  font-family: var(--font);
  font-size: 12px;
  font-weight: 550;
  cursor: pointer;
  transition: opacity 0.12s ease, transform 0.08s ease;
}
button:hover:not(:disabled) { opacity: 0.88; }
button:active:not(:disabled) { transform: translateY(1px); }
button:disabled { opacity: 0.5; cursor: not-allowed; }
button.primary { background: var(--accent); border-color: var(--accent); color: #fff; }
.presets { display: flex; gap: 6px; flex-wrap: wrap; }
.preset { font-size: 11px; padding: 4px 8px; border-radius: 6px; }
.output {
  background: var(--bg-subtle);
  border: 1px solid var(--border-subtle);
  border-radius: 9px;
  padding: 10px 12px;
  font-family: var(--mono);
  font-size: 12px;
  white-space: pre-wrap;
  word-break: break-word;
  margin: 0;
}
.output.empty { display: none; }
.lean-pills { display: flex; gap: 8px; flex-wrap: wrap; }
.meta-line { font-size: 11px; color: var(--fg-tertiary); font-family: var(--mono); word-break: break-all; }
.toast {
  position: sticky;
  bottom: 10px;
  padding: 9px 13px;
  border-radius: 10px;
  font-size: 12px;
  font-weight: 550;
  border: 1px solid var(--border);
  background: var(--bg-card);
  box-shadow: 0 6px 24px rgba(0, 0, 0, 0.14);
  display: none;
  z-index: 20;
}
.toast.show { display: block; }
.toast.ok { color: var(--fg-success); background: var(--bg-success); border-color: color-mix(in srgb, var(--fg-success) 30%, transparent); }
.toast.err { color: var(--fg-danger); background: var(--bg-danger); border-color: color-mix(in srgb, var(--fg-danger) 30%, transparent); }
.modal-backdrop {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.45);
  display: none;
  align-items: center;
  justify-content: center;
  padding: 16px;
  z-index: 50;
}
.modal-backdrop.show { display: flex; }
.modal {
  width: 100%;
  max-width: 640px;
  max-height: 82vh;
  display: flex;
  flex-direction: column;
  gap: 10px;
  background: var(--bg-card);
  border: 1px solid var(--border);
  border-radius: 12px;
  padding: 14px 16px;
  box-shadow: 0 18px 48px rgba(0, 0, 0, 0.28);
}
.modal-head { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
.modal-head h3 { margin: 0; font-size: 14px; font-weight: 650; }
.drives { display: flex; gap: 6px; flex-wrap: wrap; }
.fs-list {
  flex: 1;
  min-height: 220px;
  max-height: 360px;
  overflow-y: auto;
  border: 1px solid var(--border);
  border-radius: 8px;
  background: var(--bg-primary);
  padding: 4px;
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.fs-item {
  width: 100%;
  text-align: left;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  background: transparent;
  border: 1px solid transparent;
  padding: 6px 8px;
  border-radius: 6px;
  font-family: var(--mono);
  font-size: 12px;
}
.fs-item:hover { background: var(--bg-subtle); border-color: var(--border-subtle); }
.fs-item .sz { color: var(--fg-tertiary); font-size: 11px; flex-shrink: 0; }
.modal-foot { display: flex; align-items: center; justify-content: space-between; gap: 8px; flex-wrap: wrap; }
`.trim()

const html = `<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>QuantumMath MCP 配置页</title>
<style>${css}</style>
</head>
<body>
<div class="wrap">
  <header class="hero">
    <div class="hero-title">
      <div class="logo">QM</div>
      <div>
        <h1>QuantumMath MCP 服务配置页</h1>
        <div class="sub">原生 Rust <code>--fast-mcp</code> · 单进程内置 40 引擎 / 8 资源 / 7 Prompt</div>
      </div>
    </div>
    <span id="status-badge" class="badge badge-info"><span class="dot"></span>连接中…</span>
  </header>

  <section class="card">
    <div class="card-head">
      <h2>服务状态与性能监控</h2>
      <div class="btn-row">
        <button id="btn-refresh" type="button">刷新状态</button>
        <button id="btn-bench" type="button">实时测速</button>
        <button id="btn-clear-cache" type="button">清空缓存</button>
      </div>
    </div>
    <div class="stats-grid">
      <div class="stat"><div class="k">进程 PID</div><div id="st-pid" class="v mono">-</div></div>
      <div class="stat"><div class="k">底层引擎数</div><div id="st-tools" class="v">-</div></div>
      <div class="stat"><div class="k">并行工作线程</div><div id="st-workers" class="v">-</div></div>
      <div class="stat"><div class="k">总调用 / 错误</div><div id="st-calls" class="v">-</div></div>
      <div class="stat"><div class="k">延迟 p50 / 均值</div><div id="st-lat" class="v">-</div></div>
      <div class="stat"><div class="k">LRU 缓存 / 命中率</div><div id="st-cache" class="v">-</div></div>
    </div>
    <pre id="bench-out" class="output empty"></pre>
  </section>

  <section class="card">
    <div class="card-head">
      <h2>文件与路径配置</h2>
      <div class="btn-row">
        <button id="btn-reset" type="button">恢复默认</button>
        <button id="btn-save" class="primary" type="button">保存并应用</button>
      </div>
    </div>
    <div class="form-grid">
      <div class="field full">
        <div class="label-row">
          <label for="cfg-binary-path">MCP 可执行文件地址 (<code>quantummath-mcp.exe</code>)</label>
          <span id="chk-binary-path" class="badge badge-info">检测中</span>
        </div>
        <div class="path-row">
          <input id="cfg-binary-path" type="text" placeholder="F:\\QuantumMath-MCP\\target\\release\\quantummath-mcp.exe" />
          <button type="button" data-browse="cfg-binary-path" data-kind="file" data-ext=".exe" data-title="选择 quantummath-mcp 可执行文件">浏览…</button>
        </div>
        <div class="hint">保存时校验文件存在后写入插件 <code>mcp_config.json</code>；更换后刷新 MCP 服务生效。</div>
      </div>

      <div class="field full">
        <div class="label-row">
          <label for="cfg-data-dir">配置与数据目录 (<code>fast_config.json</code>)</label>
          <span id="chk-data-dir" class="badge badge-info">检测中</span>
        </div>
        <div class="path-row">
          <input id="cfg-data-dir" type="text" placeholder="留空使用默认 ${'${PLUGIN_DATA}'}" />
          <button type="button" data-browse="cfg-data-dir" data-kind="dir" data-title="选择配置与数据目录">浏览…</button>
          <button id="btn-data-default" type="button">默认</button>
        </div>
        <div class="hint">留空则使用插件默认持久化目录；更改后自动创建目录并写入 <code>mcp_config.json</code>。</div>
      </div>

      <div class="field full">
        <div class="label-row">
          <label for="cfg-plot-dir">绘图输出目录 (<code>math_plot</code>)</label>
          <span id="chk-plot-dir" class="badge badge-info">检测中</span>
        </div>
        <div class="path-row">
          <input id="cfg-plot-dir" type="text" placeholder="留空使用 QMATH_PLOT_DIR 或 plots_output" />
          <button type="button" data-browse="cfg-plot-dir" data-kind="dir" data-title="选择绘图输出目录">浏览…</button>
        </div>
        <div class="hint">保存后<strong>立即生效</strong>（无需重启），同时同步写入 <code>mcp_config.json</code> 环境变量。</div>
      </div>
    </div>
    <div id="cfg-path" class="meta-line">配置文件：-</div>
    <div id="mcp-cfg-path" class="meta-line">插件 mcp_config.json：-</div>
  </section>

  <section class="card">
    <div class="card-head">
      <h2>MCP 服务核心参数</h2>
    </div>
    <div class="form-grid">
      <div class="field">
        <label for="cfg-workers">工作线程数 (1–16)</label>
        <input id="cfg-workers" type="number" min="1" max="16" step="1" />
        <div class="hint"><code>qm_batch</code> 并行度立即生效；stdio 监听线程在刷新 MCP 后生效。</div>
      </div>
      <div class="field">
        <label for="cfg-timeout">默认调用超时 (ms)</label>
        <input id="cfg-timeout" type="number" min="100" max="120000" step="100" />
        <div class="hint">范围 100–120000 ms，保护 <code>smt_bv</code> 等重证明不堵死服务。</div>
      </div>
      <div class="field">
        <label for="cfg-cache-max">LRU 缓存容量 (条数)</label>
        <input id="cfg-cache-max" type="number" min="0" max="2048" step="16" />
        <div class="hint">设为 0 关闭缓存；缩小时立即淘汰旧条目。</div>
      </div>
      <div class="field">
        <label for="cfg-cache-ttl">LRU 缓存有效期 (ms)</label>
        <input id="cfg-cache-ttl" type="number" min="0" max="3600000" step="1000" />
        <div class="hint">默认 300000 ms (5 分钟)。</div>
      </div>
      <div class="switch-row">
        <div>
          <label for="cfg-compact">默认启用紧凑输出 (compact_default)</label>
          <small>裁剪冗余 Pods 与空字段以节省 Token；精确性标志与 UNKNOWN 原因始终保留。</small>
        </div>
        <input id="cfg-compact" class="switch" type="checkbox" />
      </div>
    </div>
  </section>

  <section class="card">
    <div class="card-head">
      <h2>Lean 4 / Lake / Mathlib 连接配置</h2>
      <div class="btn-row">
        <button id="btn-probe-lean" type="button">重新探测工具链</button>
      </div>
    </div>
    <div class="lean-pills">
      <span id="pill-lean" class="badge badge-warn">lean: 探测中</span>
      <span id="pill-lake" class="badge badge-warn">lake: 探测中</span>
      <span id="pill-elan" class="badge badge-warn">elan: 探测中</span>
    </div>
    <div class="form-grid">
      <div class="field full">
        <div class="label-row">
          <label for="cfg-lean-bin">lean 可执行文件路径（可选）</label>
          <span id="chk-lean-bin" class="badge badge-info">自动探测</span>
        </div>
        <div class="path-row">
          <input id="cfg-lean-bin" type="text" placeholder="留空自动探测 PATH / ~/.elan/bin" />
          <button type="button" data-browse="cfg-lean-bin" data-kind="file" data-ext=".exe" data-title="选择 lean 可执行文件">浏览…</button>
        </div>
      </div>
      <div class="field full">
        <div class="label-row">
          <label for="cfg-lake-bin">lake 可执行文件路径（可选）</label>
          <span id="chk-lake-bin" class="badge badge-info">自动探测</span>
        </div>
        <div class="path-row">
          <input id="cfg-lake-bin" type="text" placeholder="留空自动探测 PATH / ~/.elan/bin" />
          <button type="button" data-browse="cfg-lake-bin" data-kind="file" data-ext=".exe" data-title="选择 lake 可执行文件">浏览…</button>
        </div>
      </div>
      <div class="field full">
        <div class="label-row">
          <label for="cfg-elan-bin">elan 可执行文件路径（可选）</label>
          <span id="chk-elan-bin" class="badge badge-info">自动探测</span>
        </div>
        <div class="path-row">
          <input id="cfg-elan-bin" type="text" placeholder="留空自动探测 PATH / ~/.elan/bin" />
          <button type="button" data-browse="cfg-elan-bin" data-kind="file" data-ext=".exe" data-title="选择 elan 可执行文件">浏览…</button>
        </div>
      </div>
      <div class="field full">
        <div class="label-row">
          <label for="cfg-project-dir">默认 Lake 工程目录（可选）</label>
          <span id="chk-project-dir" class="badge badge-info">未设置</span>
        </div>
        <div class="path-row">
          <input id="cfg-project-dir" type="text" placeholder="包含 lakefile.toml / lakefile.lean 的目录" />
          <button type="button" data-browse="cfg-project-dir" data-kind="dir" data-title="选择默认 Lake 工程目录">浏览…</button>
        </div>
      </div>
    </div>
    <pre id="lean-hint" class="output empty"></pre>
  </section>

  <section class="card">
    <div class="card-head">
      <h2>在线快速验算沙盒</h2>
      <div class="btn-row">
        <button id="btn-eval" class="primary" type="button">运行验证</button>
      </div>
    </div>
    <div class="presets">
      <button class="preset" type="button" data-expr="Integrate[Sin[x]^2, {x, 0, Pi}]">定积分 sin²</button>
      <button class="preset" type="button" data-expr="__LIMIT_SINX__">极限 Sin[x]/x</button>
      <button class="preset" type="button" data-expr="__BV64__">64 位 smt_bv</button>
      <button class="preset" type="button" data-expr="__LEAN_AUTO__">Lean 4 auto_prove</button>
    </div>
    <input id="sandbox-expr" type="text" value="Integrate[Sin[x]^2, {x, 0, Pi}]" placeholder="输入 Wolfram / LaTeX / 标准数学表达式" />
    <pre id="sandbox-out" class="output empty"></pre>
  </section>

  <div id="toast" class="toast" role="status" aria-live="polite"></div>
</div>

<div id="fs-modal" class="modal-backdrop" role="dialog" aria-modal="true" aria-labelledby="fs-title">
  <div class="modal">
    <div class="modal-head">
      <h3 id="fs-title">选择路径</h3>
      <button id="fs-close" type="button">关闭</button>
    </div>
    <div id="fs-drives" class="drives"></div>
    <div class="path-row">
      <button id="fs-up" type="button">↑ 上一级</button>
      <input id="fs-cur" type="text" placeholder="输入目录路径后点击跳转" />
      <button id="fs-go" type="button">跳转</button>
    </div>
    <div id="fs-list" class="fs-list"></div>
    <div class="modal-foot">
      <span id="fs-hint" class="meta-line"></span>
      <div class="btn-row">
        <button id="fs-select-dir" class="primary" type="button">选择当前目录</button>
      </div>
    </div>
  </div>
</div>

<script>${safeJs}</script>
</body>
</html>
`

writeFileSync(outHtml, html, 'utf8')
const size = statSync(outHtml).size
if (size > 512 * 1024) {
  throw new Error(`Bundled HTML too large: ${size} bytes`)
}
if (/<script[^>]+src=|<link[^>]+href=/i.test(html)) {
  throw new Error('Bundled HTML must not contain external script/link tags')
}
console.log(`Built ${outHtml} (${(size / 1024).toFixed(1)} KiB)`)
