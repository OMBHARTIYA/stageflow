# Puts a stageflow icon on the desktop and in the Start menu, both opening the published
# copy. Run once, after publish.ps1; a later publish keeps them working.
#   .\scripts\add_icons.ps1           add them
#   .\scripts\add_icons.ps1 -Remove   take them away again (the program stays)
param(
    [string]$App = (Join-Path (Split-Path (Split-Path $PSScriptRoot)) "stageflow-app"),
    [switch]$Remove
)
$ErrorActionPreference = "Stop"
$exe = Join-Path $App "stageflow.exe"
if (-not $Remove -and -not (Test-Path $exe)) { Write-Host "There is no published stageflow in $App. Run publish.ps1 first." -ForegroundColor Red; exit 1 }
$shell = New-Object -ComObject WScript.Shell
foreach ($place in "Desktop", "Programs") {
    $link = Join-Path ([Environment]::GetFolderPath($place)) "stageflow.lnk"
    if ($Remove) {
        if (Test-Path $link) { Remove-Item $link; Write-Host "Removed $link" }
        continue
    }
    $s = $shell.CreateShortcut($link)
    $s.TargetPath = $exe
    $s.WorkingDirectory = $App
    $s.IconLocation = (Join-Path $App "stageflow.ico") + ",0"
    $s.Description = "Progress of items moving through stages, with a 3D model"
    $s.Save()
    Write-Host "Added $link"
}
