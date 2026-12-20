# Vérifie les prérequis puis construit l'installateur Pulse.
# Utilisation : clic droit > Exécuter avec PowerShell, ou  powershell -ExecutionPolicy Bypass -File scripts\build.ps1
$ErrorActionPreference = "Continue"
Set-Location (Split-Path -Parent $PSScriptRoot)
$log = Join-Path (Get-Location) "build.log"
"=== Pulse build $(Get-Date -Format s) ===" | Tee-Object -FilePath $log

function Check($name, $cmd) {
  $v = & cmd /c "$cmd 2>&1"
  if ($LASTEXITCODE -ne 0) { "MANQUANT : $name" | Tee-Object -FilePath $log -Append; return $false }
  "$name : $v" | Tee-Object -FilePath $log -Append; return $true
}
$ok = (Check "rustc" "rustc --version") -and (Check "cargo" "cargo --version") -and (Check "node" "node --version") -and (Check "npm" "npm --version")
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path $vswhere) {
  $vc = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
  if ($vc) { "MSVC : $vc" | Tee-Object -FilePath $log -Append } else { "MANQUANT : outils MSVC C++ (Visual Studio Build Tools, charge 'Développement Desktop en C++')" | Tee-Object -FilePath $log -Append; $ok = $false }
} else { "MANQUANT : Visual Studio Build Tools (vswhere introuvable)" | Tee-Object -FilePath $log -Append; $ok = $false }
if (-not $ok) { "Installez les outils manquants (voir README)." | Tee-Object -FilePath $log -Append; exit 1 }

"--- rustup update (Rust >= 1.92 requis) ---" | Tee-Object -FilePath $log -Append
rustup update stable 2>&1 | Tee-Object -FilePath $log -Append
"--- npm install ---" | Tee-Object -FilePath $log -Append
npm install 2>&1 | Tee-Object -FilePath $log -Append
"--- tauri build ---" | Tee-Object -FilePath $log -Append
# Signature des mises à jour : clé privée conservée hors du projet, dans ..\Pulse-signature
$sig = Join-Path (Split-Path -Parent (Get-Location)) "Pulse-signature"
if ((Test-Path "$sig\SECRET-1-TAURI_KEY_PART1.txt") -and (Test-Path "$sig\SECRET-2-TAURI_KEY_PART2.txt") -and (Test-Path "$sig\SECRET-3-TAURI_SIGNING_PRIVATE_KEY_PASSWORD.txt")) {
  $env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content "$sig\SECRET-1-TAURI_KEY_PART1.txt" -Raw).Trim() + (Get-Content "$sig\SECRET-2-TAURI_KEY_PART2.txt" -Raw).Trim()
  $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = (Get-Content "$sig\SECRET-3-TAURI_SIGNING_PRIVATE_KEY_PASSWORD.txt" -Raw).Trim()
  "Signature des mises à jour : activée" | Tee-Object -FilePath $log -Append
  npm run app:build 2>&1 | Tee-Object -FilePath $log -Append
} else {
  "Signature des mises à jour : clé absente, build local sans fichiers de mise à jour" | Tee-Object -FilePath $log -Append
  npx tauri build --config src-tauri/tauri.nosign.conf.json 2>&1 | Tee-Object -FilePath $log -Append
}
if ($LASTEXITCODE -eq 0) {
  "=== OK : installateur dans src-tauri\target\release\bundle\nsis ===" | Tee-Object -FilePath $log -Append
  Get-ChildItem src-tauri\target\release\bundle\nsis -Filter *.exe | ForEach-Object { $_.FullName } | Tee-Object -FilePath $log -Append
} else {
  "=== ÉCHEC (code $LASTEXITCODE) — voir build.log ===" | Tee-Object -FilePath $log -Append
}
