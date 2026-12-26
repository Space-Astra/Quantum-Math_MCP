$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$PluginSrc = (Resolve-Path (Join-Path $ScriptDir '..')).Path
$RepoRoot  = (Resolve-Path (Join-Path $PluginSrc '..\..')).Path
$TargetDir = Join-Path $env:USERPROFILE '.gemini\config\plugins\quantummath-fast'
$Binary    = Join-Path $RepoRoot 'target\release\quantummath-mcp.exe'

Write-Host "[1/4] Source : $PluginSrc"
Write-Host "      Target : $TargetDir"
if (-not (Test-Path $Binary)) {
  throw "Release binary not found: $Binary"
}

Write-Host "[2/4] Copying plugin bundle (preserving user config.json & global mcp_config.json)..."
New-Item -ItemType Directory -Force -Path $TargetDir | Out-Null
foreach ($sub in 'assets', 'rules', 'skills', 'server', 'scripts') {
  $srcSub = Join-Path $PluginSrc $sub
  $dstSub = Join-Path $TargetDir $sub
  if (Test-Path $dstSub) {
    Remove-Item -Recurse -Force $dstSub
  }
  Copy-Item -Recurse -Force $srcSub $dstSub
}
Copy-Item -Force (Join-Path $PluginSrc 'plugin.json') (Join-Path $TargetDir 'plugin.json')
Copy-Item -Force (Join-Path $PluginSrc 'README.md') (Join-Path $TargetDir 'README.md')

Write-Host "[3/4] Writing resolved mcp_config.json..."
$NodeExe = (Get-Command node -ErrorAction Stop).Source
$ProxyJs = Join-Path $TargetDir 'server\mcp-proxy.mjs'
$McpCfg = [ordered]@{
  mcpServers = [ordered]@{
    'quantummath-fast' = [ordered]@{
      command = $NodeExe
      args    = @($ProxyJs)
      env     = [ordered]@{
        QMATH_BIN = $Binary
      }
    }
  }
} | ConvertTo-Json -Depth 5
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText((Join-Path $TargetDir 'mcp_config.json'), $McpCfg + "`n", $Utf8NoBom)

Write-Host "[4/4] Running end-to-end selftest against installed proxy & release binary..."
& $NodeExe (Join-Path $TargetDir 'scripts\selftest-mcp.mjs')
if ($LASTEXITCODE -ne 0) {
  throw "selftest-mcp.mjs failed with exit code $LASTEXITCODE"
}

Write-Host "Done! Installed Antigravity plugin at $TargetDir"
