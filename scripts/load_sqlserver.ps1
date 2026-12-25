# Milestone 14, tried on a real server: put the synthetic facade data into SQL Server
# with real column types, to try the sqlserver connector on. Signs in with your
# Windows account; needs nothing installed besides the server. Run from the project folder:
#   powershell -ExecutionPolicy Bypass -File scripts\load_sqlserver.ps1
# -CheckOnly reads and converts the files without connecting.
param([string]$Server = 'tcp:127.0.0.1,1433', [string]$Database = 'facade', [switch]$CheckOnly)
$ErrorActionPreference = 'Stop'
$inv = [Globalization.CultureInfo]::InvariantCulture
# column = SQL type; rack is fixed-width on purpose (it comes back padded with spaces)
$tables = [ordered]@{
    panels      = [ordered]@{ panel_id = 'int'; name = 'nvarchar(40)'; block = 'nvarchar(10)'; level = 'int'; height_m = 'decimal(5,1)'; panel_type = 'nvarchar(60)'; rack = 'nchar(10)'; kit = 'nvarchar(20)'; model_guid = 'char(32)' }
    panel_steps = [ordered]@{ event_id = 'int'; panel_id = 'int'; step_no = 'int'; step = 'nvarchar(40)'; date = 'date' }
    issues      = [ordered]@{ issue_id = 'int'; panel_id = 'int'; category = 'nvarchar(60)'; team = 'nvarchar(40)'; urgent = 'bit'; opened_on = 'date'; closed_on = 'datetime2'; closed_by = 'nvarchar(60)' }
    qc_checks   = [ordered]@{ check_id = 'int'; panel = 'nvarchar(40)'; checked_on = 'date'; result = 'nvarchar(20)'; minutes = 'int' }
}
$loaded = [ordered]@{}
foreach ($name in $tables.Keys) {
    $cols = $tables[$name]
    $dt = New-Object Data.DataTable $name
    foreach ($c in $cols.Keys) {
        $t = switch -regex ($cols[$c]) { '^int' { [int] } '^decimal' { [decimal] } '^bit' { [bool] } '^date' { [datetime] } default { [string] } }
        [void]$dt.Columns.Add($c, $t)
    }
    foreach ($row in Import-Csv "output\facade\$name.csv" -Encoding UTF8) {
        $r = $dt.NewRow()
        foreach ($c in $cols.Keys) {
            $v = $row.$c
            if ($null -eq $v) { throw "$name.csv has no column $c" }
            $r[$c] = if ($v -eq '') { [DBNull]::Value } elseif ($dt.Columns[$c].DataType -eq [datetime]) { [datetime]::ParseExact($v, 'yyyy-MM-dd', $inv) } else { [Convert]::ChangeType($v, $dt.Columns[$c].DataType, $inv) }
        }
        $dt.Rows.Add($r)
    }
    $loaded[$name] = $dt
    Write-Host ("  {0,-12} {1,5} rows read" -f $name, $dt.Rows.Count)
}
if ($CheckOnly) { return }

function Open-Db([string]$db) {
    $c = New-Object Data.SqlClient.SqlConnection "Server=$Server;Database=$db;Integrated Security=true;Encrypt=true;TrustServerCertificate=true;Connect Timeout=10"
    $c.Open(); $c
}
function Invoke-Sql($c, [string]$sql) { $k = $c.CreateCommand(); $k.CommandText = $sql; $k.ExecuteScalar() }
$m = Open-Db 'master'
[void](Invoke-Sql $m "IF DB_ID('$Database') IS NULL CREATE DATABASE [$Database]")
Write-Host ('  ' + (Invoke-Sql $m 'SELECT @@VERSION').Split("`n")[0]); $m.Close()
$c = Open-Db $Database
foreach ($name in $tables.Keys) {
    $defs = ($tables[$name].GetEnumerator() | ForEach-Object { "[$($_.Key)] $($_.Value) NULL" }) -join ', '
    [void](Invoke-Sql $c "DROP TABLE IF EXISTS [dbo].[$name]; CREATE TABLE [dbo].[$name] ($defs)")
    $b = New-Object Data.SqlClient.SqlBulkCopy $c
    $b.DestinationTableName = "[dbo].[$name]"
    $b.WriteToServer($loaded[$name])
    Write-Host ("  {0,-12} {1,5} rows in SQL Server" -f $name, (Invoke-Sql $c "SELECT COUNT(*) FROM [dbo].[$name]"))
}
$c.Close()
