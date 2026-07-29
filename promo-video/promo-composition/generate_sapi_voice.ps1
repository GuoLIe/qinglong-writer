Add-Type -AssemblyName System.Speech

$voiceDir = Join-Path $PSScriptRoot "assets\voice"
New-Item -ItemType Directory -Force $voiceDir | Out-Null

$requestPath = Join-Path $PSScriptRoot "audio_request.json"
$request = Get-Content -Raw -Encoding UTF8 $requestPath | ConvertFrom-Json
$lines = $request.lines

foreach ($line in $lines) {
  $synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
  $synth.SelectVoice("Microsoft Huihui Desktop")
  $synth.Rate = 1
  $synth.Volume = 100
  $out = Join-Path $voiceDir "$($line.id).wav"
  $synth.SetOutputToWaveFile($out)
  $synth.Speak($line.text)
  $synth.SetOutputToNull()
  $synth.Dispose()
  Write-Output "$($line.id) -> $out"
}
