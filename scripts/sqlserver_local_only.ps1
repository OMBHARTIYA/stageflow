# Run once after installing SQL Server Express (instance SQLEXPRESS), as administrator.
# Express answers no network address at first. This lets it answer on 127.0.0.1:1433
# only, so programs on this computer can connect and nothing else can, and makes the
# service start by hand instead of with Windows.
#Requires -RunAsAdministrator
$ErrorActionPreference = 'Stop'
$root = 'HKLM:\SOFTWARE\Microsoft\Microsoft SQL Server'
$id = (Get-ItemProperty "$root\Instance Names\SQL" -ErrorAction SilentlyContinue).SQLEXPRESS
if (-not $id) { throw 'No SQLEXPRESS instance found: install SQL Server Express first.' }
$tcp = "$root\$id\MSSQLServer\SuperSocketNetLib\Tcp"
$local = $null
foreach ($k in Get-ChildItem $tcp | Where-Object PSChildName -match '^IP\d+$') {
    if ((Get-ItemProperty $k.PSPath).IpAddress -eq '127.0.0.1') { $local = $k.PSPath }
    else { Set-ItemProperty $k.PSPath -Name Enabled -Value 0 }
}
if (-not $local) { throw "No 127.0.0.1 entry under $tcp; nothing was switched on." }
Set-ItemProperty $local -Name Enabled -Value 1
Set-ItemProperty $local -Name TcpPort -Value '1433'
Set-ItemProperty $local -Name TcpDynamicPorts -Value ''
Set-ItemProperty $tcp -Name ListenOnAllIPs -Value 0
Set-ItemProperty $tcp -Name Enabled -Value 1
Set-Service 'MSSQL$SQLEXPRESS' -StartupType Manual
Restart-Service 'MSSQL$SQLEXPRESS' -Force
Start-Sleep 3
Get-NetTCPConnection -LocalPort 1433 -State Listen | Select-Object LocalAddress, LocalPort
Write-Host 'Done: SQL Server answers on the address above. Start it later with: Start-Service ''MSSQL$SQLEXPRESS'''
