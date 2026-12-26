# Tries dist\stageflow-setup in a folder of its own: install, update, uninstall, also while
# stageflow runs, and that the user's projects stay. Leaves the icons alone. Not for a
# computer where stageflow is installed already: Windows knows one stageflow at a time.
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot
$setup = (Get-ChildItem "$root\dist\stageflow-setup-*.exe" | Sort-Object LastWriteTime | Select-Object -Last 1).FullName
$known = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{6B0E3C52-6E0B-4C53-9C0B-5D1B7A4F2E31}_is1"
if (Test-Path $known) { Write-Host "stageflow is installed here already; not tried."; exit 1 }
$dir = Join-Path $env:TEMP "stageflow-try"
if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
$script:bad = 0
function Test-That($what, $ok) { if (-not $ok) { $script:bad++ }; Write-Host ("{0}  {1}" -f $(if ($ok) { "ok    " } else { "WRONG " }), $what) }
function Invoke-Quiet($exe, $more) { (Start-Process $exe (@("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART") + $more) -Wait -PassThru).ExitCode }
$to = @("/DIR=`"$dir`"", "/NOICONS", "/TASKS=`"`"")

Test-That "installs" ((Invoke-Quiet $setup $to) -eq 0)
Test-That "Windows lists it under installed apps" (Test-Path $known)
foreach ($f in "stageflow.exe", "README.txt", "THIRD-PARTY.txt", "viewer\pkg\viewer_bg.wasm", "configs\office.toml", "output\office\panels.csv", "samples\orders\orders.xlsx") { Test-That "has $f" (Test-Path "$dir\$f") }
Test-That "no projects in it" (-not (Get-ChildItem "$dir\projects"))
"mine" | Set-Content "$dir\projects\mine.txt"
$p = Start-Process "$dir\stageflow.exe" "serve --port 3019" -WorkingDirectory $dir -WindowStyle Hidden -PassThru
Start-Sleep 2
$page = (Invoke-WebRequest "http://127.0.0.1:3019/projects" -UseBasicParsing).Content
Test-That "runs, with the five examples" ([regex]::Matches($page, "\(synthetic\)").Count -eq 5)
$titles = foreach ($link in [regex]::Matches($page, 'href="(/open\?config=[^"]+)"')) {
    $r = Invoke-WebRequest ("http://127.0.0.1:3019" + $link.Groups[1].Value.Replace("&amp;", "&")) -UseBasicParsing
    $title = [regex]::Match($r.Content, "<title>([^<]*)").Groups[1].Value
    Test-That "opens $title" ($r.BaseResponse.ResponseUri.AbsolutePath -eq "/studio" -and -not $r.Content.Contains('class="err"'))
    $title
}
Test-That "five different ones" (@($titles | Sort-Object -Unique).Count -eq 5)
Test-That "no update while it runs" ((Invoke-Quiet $setup $to) -ne 0)
[void](Invoke-Quiet "$dir\unins000.exe" @())
Start-Sleep 2
Test-That "no uninstall while it runs" (Test-Path "$dir\stageflow.exe")
Stop-Process -Id $p.Id -Force
Start-Sleep 1
Test-That "updates" ((Invoke-Quiet $setup $to) -eq 0)
Test-That "the project is still there after an update" (Test-Path "$dir\projects\mine.txt")
[void](Invoke-Quiet "$dir\unins000.exe" @())
foreach ($i in 1..20) { if (Test-Path "$dir\unins000.exe") { Start-Sleep 1 } }
Test-That "uninstalls" (-not (Test-Path "$dir\stageflow.exe") -and -not (Test-Path $known))
Test-That "the project is still there after that" (Test-Path "$dir\projects\mine.txt")
Write-Host "left: $((Get-ChildItem $dir -Recurse -File | ForEach-Object { $_.FullName.Substring($dir.Length + 1) }) -join ', ')"
Remove-Item $dir -Recurse -Force
Write-Host "$script:bad wrong"
exit $script:bad
