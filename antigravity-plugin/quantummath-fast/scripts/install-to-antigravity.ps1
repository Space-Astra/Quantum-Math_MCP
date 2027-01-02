param(
  [switch]$KeepStandaloneMcp
)

$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$PluginSrc = (Resolve-Path (Join-Path $ScriptDir '..')).Path
$RepoRoot  = (Resolve-Path (Join-Path $PluginSrc '..\..')).Path
$TargetDir = Join-Path $env:USERPROFILE '.gemini\config\plugins\quantummath-fast'
$GlobalMcp = Join-Path $env:USERPROFILE '.gemini\config\mcp_config.json'
$Binary    = Join-Path $RepoRoot 'target\release\quantummath-mcp.exe'
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)

Write-Host "[1/5] Source : $PluginSrc"
Write-Host "      Target : $TargetDir"
if (-not (Test-Path $Binary)) {
  throw "Release binary not found: $Binary"
}

Write-Host "[2/5] Copying plugin bundle (removing obsolete Node server/ wrapper)..."
New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null
$OldServer = Join-Path $TargetDir 'server'
if (Test-Path $OldServer) {
  Remove-Item -Recurse -Force $OldServer -ErrorAction SilentlyContinue
  if (Test-Path $OldServer) {
    Write-Warning "Old server/ directory is still locked by a running process; it will stop being used after restart."
  }
}
foreach ($sub in 'assets', 'rules', 'skills', 'scripts') {
  $srcSub = Join-Path $PluginSrc $sub
  $dstSub = Join-Path $TargetDir $sub
  New-Item -ItemType Directory -Force -Path $dstSub | Out-Null
  Copy-Item -Recurse -Force (Join-Path $srcSub '*') $dstSub
}
Copy-Item -Force (Join-Path $PluginSrc 'plugin.json') (Join-Path $TargetDir 'plugin.json')
Copy-Item -Force (Join-Path $PluginSrc 'README.md') (Join-Path $TargetDir 'README.md')

Write-Host "[3/5] Writing native Rust --fast-mcp plugin mcp_config.json..."
$McpCfg = [ordered]@{
  mcpServers = [ordered]@{
    'quantummath-fast' = [ordered]@{
      command = $Binary
      args    = @('--fast-mcp', '--plugin-root=${PLUGIN_ROOT}', '--data-dir=${PLUGIN_DATA}')
      env     = [ordered]@{
        QMATH_WORKERS = '4'
      }
    }
  }
} | ConvertTo-Json -Depth 5
[System.IO.File]::WriteAllText((Join-Path $TargetDir 'mcp_config.json'), $McpCfg + "`n", $Utf8NoBom)

Write-Host "[4/5] Checking standalone global mcp_config.json (never touches config.json)..."
if (-not $KeepStandaloneMcp -and (Test-Path $GlobalMcp)) {
  $NodeExe = (Get-Command node -ErrorAction Stop).Source
  $Stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
  $NodeRemoveStandalone = @"
const fs = require('fs');
const path = process.argv[1];
const bakPath = process.argv[2];
const raw = fs.readFileSync(path, 'utf8');
const data = JSON.parse(raw);
if (data && data.mcpServers && Object.prototype.hasOwnProperty.call(data.mcpServers, 'quantummath')) {
  fs.writeFileSync(bakPath, raw, 'utf8');
  delete data.mcpServers.quantummath;
  fs.writeFileSync(path, JSON.stringify(data, null, 2) + '\n', 'utf8');
  console.log('REMOVED:' + bakPath);
} else {
  console.log('NONE');
}
"@
  $BakPath = "$GlobalMcp.bak-quantummath-$Stamp"
  $out = & $NodeExe -e $NodeRemoveStandalone $GlobalMcp $BakPath
  if ($LASTEXITCODE -ne 0) {
    throw "Failed updating $GlobalMcp"
  }
  if ($out -like 'REMOVED:*') {
    Write-Host "      Removed redundant standalone 'quantummath' entry (backup: $($out.Substring(8)))"
  } else {
    Write-Host "      No standalone 'quantummath' entry present."
  }
} else {
  Write-Host "      Skipped global mcp_config.json cleanup."
}

Write-Host "[5/5] Running end-to-end selftest directly against native Rust --fast-mcp binary..."
$NodeExe = (Get-Command node -ErrorAction Stop).Source
& $NodeExe (Join-Path $TargetDir 'scripts\selftest-mcp.mjs')
if ($LASTEXITCODE -ne 0) {
  throw "selftest-mcp.mjs failed with exit code $LASTEXITCODE"
}

Write-Host "Done! Installed self-contained Antigravity plugin at $TargetDir"
