# Speaks every line of script.json with a voice built into Windows (nothing is sent
# anywhere) and notes when each word starts, for the captions.
# -Voice Heera (Indian English), Mark or David (US), Zira (US); each keeps its own files in build\<voice>.
# -Rate makes it slower (-10) or faster (10), in percent.
param([string]$Voice = 'Zira', [int]$Rate = -4)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Runtime.WindowsRuntime
[void][Windows.Media.SpeechSynthesis.SpeechSynthesizer, Windows.Media, ContentType = WindowsRuntime]
[void][Windows.Storage.Streams.DataReader, Windows.Storage.Streams, ContentType = WindowsRuntime]
$asTask = ([WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
function Wait-Op($op, [Type]$t) { $k = $asTask.MakeGenericMethod($t).Invoke($null, @($op)); $k.Wait(); $k.Result }
$syn = New-Object Windows.Media.SpeechSynthesis.SpeechSynthesizer
$syn.Voice = [Windows.Media.SpeechSynthesis.SpeechSynthesizer]::AllVoices | Where-Object DisplayName -eq "Microsoft $Voice" | Select-Object -First 1
if (-not $syn.Voice -or $syn.Voice.DisplayName -ne "Microsoft $Voice") { throw "This computer has no voice called $Voice" }
$syn.Options.IncludeWordBoundaryMetadata = $true
$here = Split-Path $MyInvocation.MyCommand.Path
$dir = "$here\build\$($Voice.ToLower())"; [void](New-Item -ItemType Directory -Force $dir)
$out = [ordered]@{}
foreach ($l in (Get-Content "$here\script.json" -Raw -Encoding UTF8 | ConvertFrom-Json)) {
    $text = [Security.SecurityElement]::Escape($l.say)
    $ssml = "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='$($syn.Voice.Language)'><prosody rate='$('{0:+0;-0;+0}' -f $Rate)%' pitch='+7%'>$text</prosody></speak>"
    $s = Wait-Op ($syn.SynthesizeSsmlToStreamAsync($ssml)) ([Windows.Media.SpeechSynthesis.SpeechSynthesisStream])
    $rd = New-Object Windows.Storage.Streams.DataReader ($s.GetInputStreamAt(0))
    [void](Wait-Op ($rd.LoadAsync([uint32]$s.Size)) ([uint32]))
    $b = New-Object byte[] $s.Size; $rd.ReadBytes($b)
    [IO.File]::WriteAllBytes("$dir\$($l.id).wav", $b)
    $words = @(foreach ($tr in $s.TimedMetadataTracks) { foreach ($c in $tr.Cues) { , @([math]::Round($c.StartTime.TotalSeconds, 3), [string]$c.Text) } })
    $out[$l.id] = $words
    "$($l.id): $($b.Length) bytes, $($words.Count) words"
}
[IO.File]::WriteAllText("$dir\words.json", ($out | ConvertTo-Json -Depth 5 -Compress))
