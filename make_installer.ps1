# Makes one file to give to other people: dist\stageflow-setup-<version>.exe
#   .\make_installer.ps1
# It holds the program, the 3D viewer and the made-up examples. Never your projects: the
# examples are made fresh, and only the files named here are packed.
# Needs Inno Setup 6 (free, jrsoftware.org). Raise `version` in Cargo.toml for a new version.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
function Stop-Here($why) { Write-Host "`nNo installer made: $why" -ForegroundColor Red; exit 1 }

$places = "$(Split-Path $PSScriptRoot)\_tools\InnoSetup", "${env:ProgramFiles(x86)}\Inno Setup 6", "$env:LOCALAPPDATA\Programs\Inno Setup 6"
$iscc = $places | ForEach-Object { "$_\ISCC.exe" } | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { Stop-Here "Inno Setup 6 is not installed. It is free, from https://jrsoftware.org/isdl.php" }
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "([\d.]+)"').Groups[1].Value

Write-Host "1 of 4  Testing..." -ForegroundColor Cyan
cargo test --workspace
if ($LASTEXITCODE -ne 0) { Stop-Here "a test failed." }

Write-Host "`n2 of 4  Building the fast version (a few minutes)..." -ForegroundColor Cyan
& "$PSScriptRoot\build-viewer.ps1" | Out-Null
if ($LASTEXITCODE -ne 0) { Stop-Here "the 3D viewer did not build." }
cargo build --release
if ($LASTEXITCODE -ne 0) { Stop-Here "the program did not build. If it says 'cannot open file', close the stageflow started from target\release." }

Write-Host "`n3 of 4  Gathering the files..." -ForegroundColor Cyan
$files = Join-Path $PSScriptRoot "target\installer"
if (Test-Path $files) { Remove-Item $files -Recurse -Force }
New-Item -ItemType Directory -Force "$files\viewer\pkg", "$files\configs", "$files\samples" | Out-Null
Copy-Item "target\release\stageflow.exe", "scripts\app\stageflow.ico", "installer\README.txt" $files
Copy-Item "viewer\pkg\viewer.js", "viewer\pkg\viewer_bg.wasm" "$files\viewer\pkg"
foreach ($c in "office", "office_brackets", "office_folder", "steel", "batches") { Copy-Item "configs\$c.toml" "$files\configs" }
# only what Git knows of the samples, so nothing put there by accident goes along
foreach ($f in git ls-files samples) {
    New-Item -ItemType Directory -Force (Split-Path "$files\$f") | Out-Null
    Copy-Item $f "$files\$f"
}
Push-Location $files
foreach ($set in "office", "steel", "batches") {
    & ".\stageflow.exe" generate --dataset $set | Out-Null
    if ($LASTEXITCODE -ne 0) { Pop-Location; Stop-Here "the example data '$set' could not be made." }
}
Pop-Location

# The licences of the open-source parts ask to be passed on with the program.
$parts = cargo tree --workspace -e normal --target x86_64-pc-windows-msvc --target wasm32-unknown-unknown --prefix none -f "{p}|{l}" |
    ForEach-Object { $_ -replace " \(\*\)$", "" } | Where-Object { $_ -match "^\S+ v\S+( \(proc-macro\))?\|" } | Sort-Object -Unique
if ($LASTEXITCODE -ne 0 -or @($parts).Count -lt 50) { Stop-Here "the list of open-source parts could not be made." }
$text = New-Object Text.StringBuilder
[void]$text.AppendLine("stageflow is built with these open-source parts (name, version, licence), and with the")
[void]$text.AppendLine("Rust standard library (MIT or Apache-2.0). SQLite, inside libsqlite3-sys, is public domain.`r`n")
$licences = @{}
$order = @()
foreach ($p in $parts) {
    $what, $licence = $p.Split("|")
    $name, $v = ($what -replace " \(proc-macro\)", "").Split(" ")
    [void]$text.AppendLine("  $name $($v.Substring(1))  $licence")
    $home_ = Get-Item "$env:USERPROFILE\.cargo\registry\src\*\$name-$($v.Substring(1))" -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $home_) { continue }
    foreach ($f in Get-ChildItem $home_ -File | Where-Object { $_.Name -match "^(LICEN[SC]E|COPYING|NOTICE|COPYRIGHT)" }) {
        $words = [IO.File]::ReadAllText($f.FullName).Trim()
        if (-not $licences.ContainsKey($words)) { $licences[$words] = @(); $order += $words }
        $licences[$words] += "$name $($v.Substring(1))"
    }
}
foreach ($words in $order) {
    [void]$text.AppendLine("`r`n" + "=" * 78 + "`r`n" + (($licences[$words] | Select-Object -Unique) -join ", ") + "`r`n" + "-" * 78 + "`r`n" + $words)
}
[IO.File]::WriteAllText("$files\THIRD-PARTY.txt", $text.ToString())
Write-Host "$(@($parts).Count) open-source parts, $($order.Count) licence texts"

Write-Host "`n4 of 4  Packing..." -ForegroundColor Cyan
& $iscc /Qp "/DVersion=$version" "/DFiles=$files" "/DOut=$PSScriptRoot\dist" "installer\stageflow.iss"
if ($LASTEXITCODE -ne 0) { Stop-Here "Inno Setup reported an error." }
$setup = Get-Item "dist\stageflow-setup-$version.exe"
Write-Host "`nMade $($setup.FullName) ($([math]::Round($setup.Length / 1MB, 1)) MB)" -ForegroundColor Green
Write-Host "SHA-256: $((Get-FileHash $setup).Hash)"
