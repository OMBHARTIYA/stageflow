# Makes the production copy: a folder of its own with the fast build, that keeps
# working while the code here is being changed.
#   .\publish.ps1           test, build, copy to ..\stageflow-app
#   .\publish.ps1 -Undo     put the version before the last publish back
# The projects folder over there (the user's own data) is never touched.
param(
    [string]$To = (Join-Path (Split-Path $PSScriptRoot) "stageflow-app"),
    [switch]$Undo
)
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
$exe = Join-Path $To "stageflow.exe"
$before = Join-Path $To "previous"

function Test-Same($a, $b) { (Test-Path $a) -and (Test-Path $b) -and (Get-FileHash $a).Hash -eq (Get-FileHash $b).Hash }
function Stop-Here($why) { Write-Host "`nNot published: $why" -ForegroundColor Red; exit 1 }

# Windows locks a program while it runs, so it can't be replaced then
if (Get-Process stageflow -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
    Stop-Here "the production stageflow is running. Close its window, then try again."
}

if ($Undo) {
    if (-not (Test-Path "$before\stageflow.exe")) { Stop-Here "there is no earlier version in $before." }
    Copy-Item "$before\stageflow.exe" $exe -Force
    Copy-Item "$before\pkg\*" "$To\viewer\pkg" -Force
    Write-Host "The earlier version is back in $To" -ForegroundColor Green
    exit 0
}

# the same for the fast version in this folder, which is about to be built again
foreach ($f in Get-ChildItem "target\release\stageflow.exe", "target\release\build\stageflow\*\out\stageflow.exe" -ErrorAction SilentlyContinue) {
    try { [IO.File]::Open($f.FullName, "Open", "ReadWrite", "None").Close() }
    catch { Stop-Here "a stageflow started from target\release is still running. Press Ctrl+C in its terminal (or close it), then try again." }
}

Write-Host "1 of 3  Testing..." -ForegroundColor Cyan
cargo test --workspace
if ($LASTEXITCODE -ne 0) { Stop-Here "a test failed. Production keeps its version." }

Write-Host "`n2 of 3  Building the fast version (a few minutes)..." -ForegroundColor Cyan
& "$PSScriptRoot\build-viewer.ps1" | Out-Null
if ($LASTEXITCODE -ne 0) { Stop-Here "the 3D viewer did not build." }
cargo build --release
if ($LASTEXITCODE -ne 0) { Stop-Here "the program did not build." }

Write-Host "`n3 of 3  Copying to $To ..." -ForegroundColor Cyan
New-Item -ItemType Directory -Force "$To\viewer\pkg", "$To\configs", "$To\projects" | Out-Null
# publishing the same version again keeps the older one for -Undo
if ((Test-Path $exe) -and -not (Test-Same "target\release\stageflow.exe" $exe)) {
    New-Item -ItemType Directory -Force "$before\pkg" | Out-Null
    Copy-Item $exe $before -Force
    Copy-Item "$To\viewer\pkg\*" "$before\pkg" -Force
}
Copy-Item "target\release\stageflow.exe" $exe -Force
Copy-Item "viewer\pkg\*" "$To\viewer\pkg" -Force
$start = "Start stageflow.cmd"
if (-not (Test-Same "scripts\app\$start" "$To\$start")) { Copy-Item "scripts\app\$start" $To -Force }
Copy-Item "scripts\app\stageflow.ico" $To -Force
Copy-Item "samples" $To -Recurse -Force
# the examples that need no database or other server, and their made-up data
foreach ($c in "office", "office_brackets", "office_folder", "steel", "batches") { Copy-Item "configs\$c.toml" "$To\configs" -Force }
foreach ($set in "office", "steel", "batches") {
    if (-not (Test-Path "output\$set")) {
        & "target\release\stageflow.exe" generate --dataset $set | Out-Null
        if ($LASTEXITCODE -ne 0) { Stop-Here "the example data '$set' could not be made." }
    }
    New-Item -ItemType Directory -Force "$To\output\$set" | Out-Null
    Get-ChildItem "output\$set" -File | Copy-Item -Destination "$To\output\$set" -Force
}
New-Item -ItemType Directory -Force "$To\output\office\incoming" | Out-Null
Write-Host "`nPublished. Start it with 'Start stageflow.cmd' in $To" -ForegroundColor Green
