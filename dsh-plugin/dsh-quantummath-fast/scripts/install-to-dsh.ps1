param(
    [string]$DshPluginsRoot = "C:\DSH-plugins\desktop",
    [string]$DshHome = "$env:USERPROFILE\.dsh",
    [string]$DshProfile = "desktop",
    [string]$DshCli = "C:\AI\.DSH\resources\runtime\cli\bin\dsh.cmd",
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
$ProfileNodeModules = Join-Path $ProfileDir "node_modules"
$JunctionPath = Join-Path $ProfileNodeModules $PluginName
$Utf8NoBom = New-Object System.Text.UTF8Encoding($false)

Write-Host "[1/4] RepoRoot: $RepoRoot"
if (-not (Test-Path $ReleaseBin)) {
    throw "Release binary not found at $ReleaseBin. Run 'cargo build --release --workspace' first."
}

Write-Host "[2/4] Syncing plugin files & quantummath-fast skill..."
New-Item -ItemType Directory -Force -Path $TargetPluginDir | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $TargetPluginDir "lib") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $TargetPluginDir "scripts") | Out-Null

Copy-Item -Force (Join-Path $PluginSrcDir "package.json") (Join-Path $TargetPluginDir "package.json")
Copy-Item -Force (Join-Path $PluginSrcDir "icon.svg") (Join-Path $TargetPluginDir "icon.svg")
Copy-Item -Force (Join-Path $PluginSrcDir "README.md") (Join-Path $TargetPluginDir "README.md")
Copy-Item -Force (Join-Path $PluginSrcDir "lib\*.js") (Join-Path $TargetPluginDir "lib")
Copy-Item -Force (Join-Path $PluginSrcDir "scripts\*") (Join-Path $TargetPluginDir "scripts")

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

Write-Host "[3/4] Registering bundle '$PluginName' into DSH profile '$DshProfile'..."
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

Write-Host "Plugin dir    : $TargetPluginDir"
Write-Host "Profile link  : $JunctionPath -> $TargetPluginDir"
Write-Host "Profile backup: $BackupPath"
Write-Host "Skill dir     : $TargetSkillDir"

if (-not $SkipSelfTest) {
    Write-Host "[4/4] Running selftest against live release binary..."
    node (Join-Path $TargetPluginDir "scripts\selftest-plugin.mjs")
    if ($LASTEXITCODE -ne 0) {
        throw "selftest-plugin.mjs failed with exit code $LASTEXITCODE"
    }
}

Write-Host "Done! Restart or reload DeepSeek Harness to activate '$PluginName' and skill 'quantummath-fast'."
