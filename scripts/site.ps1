# Puts the website together in site\dist: the pages, the install script and the installer, with the installer's
# version and SHA-256 written into both. Build the installer first (scripts\package.ps1).
#   pwsh scripts\site.ps1            builds site\dist
#   pwsh scripts\site.ps1 -Deploy    and publishes it (Cloudflare, at effodio.nhaajt.com)
param([switch]$Deploy)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$version = (Get-Content "$root\app\src-tauri\tauri.conf.json" -Raw | ConvertFrom-Json).version
$installer = "$root\target\release\bundle\nsis\Effodio_${version}_x64-setup.exe"
if (-not (Test-Path $installer)) { throw "There's no installer for $version yet: run scripts\package.ps1" }
$sha256 = (Get-FileHash $installer -Algorithm SHA256).Hash.ToLowerInvariant()
$setupBytes = (Get-Item $installer).Length
# Every model and tool file, from the helper that will check them: the install script fetches them all.
$helper = "$root\app\src-tauri\binaries\effodio-helper-x86_64-pc-windows-msvc.exe"
$env:PATH = "$root\app\src-tauri\libraries;$env:PATH"
$files = (& $helper files | Out-String).Trim()
if ($LASTEXITCODE -ne 0 -or -not $files.StartsWith("[")) { throw "the helper didn't list its files" }
# Effodio's own copy is only named in the script once it has every file.
$mirror = "https://effodio.nhaajt.com/models/"
$list = $files | ConvertFrom-Json
$whole = -not ($list | Where-Object {
  try { (Invoke-WebRequest "$mirror$($_.name)" -Method Head -TimeoutSec 20).StatusCode -ne 200 } catch { $true }
})
if (-not $whole) {
  foreach ($file in $list) { $file.urls = @($file.urls | Where-Object { -not $_.StartsWith($mirror) }) }
  $files = ConvertTo-Json @($list) -Depth 4 -Compress
  "no full copy at $mirror yet: the install script names only the makers' addresses"
}

$out = "$root\site\dist"
Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$out\download" | Out-Null
$site = "$root\site"
Get-ChildItem $site -File -Recurse | Where-Object { $_.FullName -notlike "$out\*" -and $_.FullName -notlike "$site\.wrangler\*" -and $_.Extension -ne ".jsonc" -and $_.Name -ne "worker.js" } | ForEach-Object {
  $target = Join-Path $out $_.FullName.Substring($site.Length + 1)
  New-Item -ItemType Directory -Force (Split-Path $target) | Out-Null
  if ($_.Extension -in ".html", ".ps1", ".js", ".json") {
    $text = (Get-Content $_.FullName -Raw).Replace("__VERSION__", $version).Replace("__SHA256__", $sha256).Replace("__SETUP_BYTES__", "$setupBytes").Replace("__FILES__", $files.Replace("'", "''"))
    [IO.File]::WriteAllText($target, $text, [Text.UTF8Encoding]::new($false))
  } else {
    Copy-Item $_.FullName $target
  }
}
Copy-Item $installer "$out\download"
"site\dist is ready: Effodio $version, SHA-256 $sha256"

if ($Deploy) {
  Push-Location "$root\site"
  try { npx --yes wrangler@latest deploy } finally { Pop-Location }
  if ($LASTEXITCODE -ne 0) { throw "the site didn't deploy" }
}
