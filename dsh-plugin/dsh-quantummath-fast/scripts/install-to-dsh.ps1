param(
    [string]$DshPluginsRoot = "C:\DSH-plugins\desktop",
    [string]$DshHome = "$env:USERPROFILE\.dsh",
    [string]$DshProfile = "desktop",
    [string]$DshCli = "C:\AI\.DSH\resources\runtime\cli\bin\dsh.cmd",
    [switch]$KeepStandaloneMcp,
    [switch]$SkipSelfTest
)

$ErrorActionPreference = "Stop"

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$PluginSrcDir = (Resolve-Path (Join-Path $ScriptDir "..")).Path
$RepoRoot = (Resolve-Path (Join-Path $PluginSrcDir "..\..")).Path
$ReleaseBin = Join-Path $RepoRoot "target\release\quantummath-mcp.exe"
$PluginName = "dsh-quantummath-fast"
$TargetPluginDir = Join-Path $DshPluginsRoot $PluginName
$SkillSrcDir = Join-Path $PluginSrcDir "skills\quantummath-fast"
$TargetSkillDir = Join-Path $DshHome "skills\quantummath-fast"
$ProfileDir = Join-Path $DshHome "profiles\$DshProfile"
$ProfilePkgPath = Join-Path $ProfileDir "package.json"
$ProfilePatchPath = Join-Path $ProfileDir "cordis.patch.yml"
$ProfileNodeModules = Join-Path $ProfileDir "node_modules"
$JunctionPath = Join-Path $ProfileNodeModules $PluginName
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)

Write-Host "[1/5] RepoRoot: $RepoRoot"
if (-not (Test-Path $ReleaseBin)) {
    throw "Release binary not found at $ReleaseBin. Run 'cargo build --release --workspace' first."
}

Write-Host "[2/5] Syncing plugin files & quantummath-fast skill..."
New-Item -ItemType Directory -Force -Path $TargetPluginDir | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $TargetPluginDir "lib") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $TargetPluginDir "scripts") | Out-Null

Copy-Item -Force (Join-Path $PluginSrcDir "package.json") (Join-Path $TargetPluginDir "package.json")
Copy-Item -Force (Join-Path $PluginSrcDir "icon.svg") (Join-Path $TargetPluginDir "icon.svg")
Copy-Item -Force (Join-Path $PluginSrcDir "README.md") (Join-Path $TargetPluginDir "README.md")
Copy-Item -Force (Join-Path $PluginSrcDir "lib\*.js") (Join-Path $TargetPluginDir "lib")
Copy-Item -Force (Join-Path $PluginSrcDir "scripts\*") (Join-Path $TargetPluginDir "scripts")
$LocaleSrc = Join-Path $PluginSrcDir "locale"
if (Test-Path $LocaleSrc) {
    $LocaleDst = Join-Path $TargetPluginDir "locale"
    New-Item -ItemType Directory -Force -Path $LocaleDst | Out-Null
    Copy-Item -Force (Join-Path $LocaleSrc "*.json") $LocaleDst
}

# Render cordis.patch.yml with exact local binaryPath (UTF-8 without BOM)
$PatchTemplate = Get-Content -Path (Join-Path $PluginSrcDir "cordis.patch.yml") -Raw -Encoding UTF8
$PatchRendered = $PatchTemplate -replace "binaryPath:\s*'[^']*quantummath-mcp\.exe'", "binaryPath: '$ReleaseBin'"
[System.IO.File]::WriteAllText((Join-Path $TargetPluginDir "cordis.patch.yml"), $PatchRendered, $Utf8NoBom)

# Sync skill + references/
if (Test-Path $TargetSkillDir) {
    Remove-Item -Recurse -Force $TargetSkillDir
}
New-Item -ItemType Directory -Force -Path $TargetSkillDir | Out-Null
Copy-Item -Recurse -Force (Join-Path $SkillSrcDir "*") $TargetSkillDir

Write-Host "[3/5] Registering bundle '$PluginName' into DSH profile '$DshProfile'..."
if (-not (Test-Path $ProfilePkgPath)) {
    throw "DSH profile package.json not found at $ProfilePkgPath"
}

$Stamp = Get-Date -Format "yyyyMMdd-HHmmss"
$BackupPath = "$ProfilePkgPath.bak-$PluginName-$Stamp"
Copy-Item -Force $ProfilePkgPath $BackupPath

$LinkSpec = "link:" + ($TargetPluginDir -replace '\\', '/')
$NodeUpdateScript = @"
const fs = require('fs');
const pkgPath = process.argv[1];
const pluginName = process.argv[2];
const linkSpec = process.argv[3];
const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8'));
pkg.dependencies = pkg.dependencies || {};
pkg.dependencies[pluginName] = linkSpec;
pkg.dsh = pkg.dsh || {};
pkg.dsh.profile = pkg.dsh.profile || {};
pkg.dsh.profile.bundles = Array.isArray(pkg.dsh.profile.bundles) ? pkg.dsh.profile.bundles : [];
if (!pkg.dsh.profile.bundles.includes(pluginName)) {
  pkg.dsh.profile.bundles.push(pluginName);
}
fs.writeFileSync(pkgPath, JSON.stringify(pkg, null, 2) + '\n', 'utf8');
"@
node -e $NodeUpdateScript $ProfilePkgPath $PluginName $LinkSpec
if ($LASTEXITCODE -ne 0) {
    Copy-Item -Force $BackupPath $ProfilePkgPath
    throw "Failed to update $ProfilePkgPath (restored backup)"
}

# Create Windows directory junction in profile node_modules
New-Item -ItemType Directory -Force -Path $ProfileNodeModules | Out-Null
if (Test-Path $JunctionPath) {
    $item = Get-Item $JunctionPath -Force
    if ($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) {
        cmd /c rmdir "$JunctionPath" | Out-Null
    } else {
        Remove-Item -Recurse -Force $JunctionPath
    }
}
cmd /c mklink /J "$JunctionPath" "$TargetPluginDir" | Out-Null
if ($LASTEXITCODE -ne 0) {
    throw "Failed to create directory junction $JunctionPath -> $TargetPluginDir"
}

# Keep pnpm-lock.yaml in sync offline (safe backup/rollback)
$DshNode = "C:\AI\.DSH\resources\runtime\primary-runtime\dependencies\node\bin\node.exe"
$DshPnpm = "C:\AI\.DSH\resources\runtime\primary-runtime\dependencies\pnpm\bin\pnpm.cjs"
$LockPath = Join-Path $ProfileDir "pnpm-lock.yaml"
if ((Test-Path $DshNode) -and (Test-Path $DshPnpm) -and (Test-Path $LockPath)) {
    $LockBak = "$LockPath.bak-$PluginName-$Stamp"
    Copy-Item -Force $LockPath $LockBak
    Push-Location $ProfileDir
    try {
        & $DshNode $DshPnpm install --offline --lockfile-only | Out-Null
        if ($LASTEXITCODE -ne 0) {
            Copy-Item -Force $LockBak $LockPath
            Write-Warning "pnpm-lock.yaml offline sync skipped (restored backup); Junction & package.json remain active."
        }
    } finally {
        Pop-Location
    }
}

Write-Host "[4/5] Removing duplicate standalone 'mcp-server-QuantumMath-MCP' entries from profile cordis.patch.yml..."
if (-not $KeepStandaloneMcp -and (Test-Path $ProfilePatchPath)) {
    $PatchBak = "$ProfilePatchPath.bak-$PluginName-$Stamp"
    $NodeCleanPatch = @"
const fs = require('fs');
const patchPath = process.argv[1];
const bakPath = process.argv[2];
const raw = fs.readFileSync(patchPath, 'utf8');
if (!raw.includes('mcp-server-QuantumMath-MCP')) {
  console.log('NONE');
  process.exit(0);
}
const eol = raw.includes('\r\n') ? '\r\n' : '\n';
const lines = raw.split(/\r?\n/);
const header = [];
const blocks = [];
let cur = null;
for (const line of lines) {
  if (/^- /.test(line)) {
    if (cur) blocks.push(cur);
    cur = [line];
  } else if (cur) {
    cur.push(line);
  } else {
    header.push(line);
  }
}
if (cur) blocks.push(cur);

const kept = [];
let removed = 0;
for (const blk of blocks) {
  const txt = blk.join('\n');
  const ids = [...txt.matchAll(/^\s*-?\s*id:\s*(\S+)/gm)].map(m => m[1]);
  if (ids.includes('mcp-server-QuantumMath-MCP')) {
    const others = ids.filter(id => id !== 'mcp-server-QuantumMath-MCP');
    if (others.length > 0) {
      throw new Error('Refusing to strip shared YAML block containing other ids: ' + others.join(', '));
    }
    removed += 1;
    continue;
  }
  kept.push(blk);
}

if (removed > 0) {
  const out = [...header, ...kept.flat()].join(eol);
  if (out.includes('mcp-server-QuantumMath-MCP')) {
    throw new Error('Standalone mcp-server-QuantumMath-MCP reference still remains after cleanup.');
  }
  for (const sentinel of ['claude-xiaojie-memory', 'mcp-server-baai', 'blender-mcp', 'orchestrator']) {
    if (raw.includes(sentinel) && !out.includes(sentinel)) {
      throw new Error('Safety check failed: sentinel missing after cleanup: ' + sentinel);
    }
  }
  fs.writeFileSync(bakPath, raw, 'utf8');
  fs.writeFileSync(patchPath, out, 'utf8');
  console.log('REMOVED:' + removed + ':' + bakPath);
} else {
  console.log('NONE');
}
"@
    $cleanOut = node -e $NodeCleanPatch $ProfilePatchPath $PatchBak
    if ($LASTEXITCODE -ne 0) {
        throw "Failed cleaning $ProfilePatchPath (original untouched)"
    }
    if ($cleanOut -like 'REMOVED:*') {
        Write-Host "      $cleanOut"
    } else {
        Write-Host "      No standalone 'mcp-server-QuantumMath-MCP' entries present."
    }
} else {
    Write-Host "      Skipped cordis.patch.yml standalone MCP cleanup."
}

# Prune excessive historical backups created by this installer (keep 2 newest per base filename)
foreach ($baseName in 'package.json', 'pnpm-lock.yaml', 'cordis.patch.yml') {
    $baks = Get-ChildItem -Path $ProfileDir -File -Filter "$baseName.bak-$PluginName-*" -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending
    if ($baks.Count -gt 2) {
        $baks | Select-Object -Skip 2 | Remove-Item -Force -ErrorAction SilentlyContinue
    }
}

Write-Host "Plugin dir    : $TargetPluginDir"
Write-Host "Profile link  : $JunctionPath -> $TargetPluginDir"
Write-Host "Profile backup: $BackupPath"
Write-Host "Skill dir     : $TargetSkillDir"

if (-not $SkipSelfTest) {
    Write-Host "[5/5] Running selftest (lazy start, cache, batch, idle auto-shutdown)..."
    node (Join-Path $TargetPluginDir "scripts\selftest-plugin.mjs")
    if ($LASTEXITCODE -ne 0) {
        throw "selftest-plugin.mjs failed with exit code $LASTEXITCODE"
    }
}

Write-Host "Done! Restart or reload DeepSeek Harness to activate '$PluginName' (no standalone MCP needed)."
