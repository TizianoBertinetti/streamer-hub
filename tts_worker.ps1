# Worker de TTS para Streamer Hub.
# Al arrancar lista las voces y salidas de audio SAPI; después lee trabajos por stdin
# (una línea = JSON en base64 con voice/output/volume/rate/text) y habla cada uno.
# Se ejecuta en 64 bits y, si hace falta, en 32 bits (voces Loquendo y otras SAPI5 viejas).

[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false

function Send([string]$msg) {
    [Console]::Out.WriteLine($msg)
    [Console]::Out.Flush()
}

$voice = New-Object -ComObject SAPI.SpVoice
$voices = @{}
foreach ($token in $voice.GetVoices()) {
    $name = $token.GetDescription()
    $voices[$name] = $token
    Send ('VOICE|' + $name)
}
$outputs = @{}
foreach ($token in $voice.GetAudioOutputs()) {
    $name = $token.GetDescription()
    $outputs[$name] = $token
    Send ('OUTPUT|' + $name)
}
$defaultOutput = $voice.AudioOutput
Send 'READY'

while ($null -ne ($line = [Console]::In.ReadLine())) {
    try {
        $json = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($line))
        $job = $json | ConvertFrom-Json
        if ($voices.ContainsKey($job.voice)) { $voice.Voice = $voices[$job.voice] }
        if ($job.output -and $outputs.ContainsKey($job.output)) {
            $voice.AudioOutput = $outputs[$job.output]
        } else {
            $voice.AudioOutput = $defaultOutput
        }
        $voice.Volume = [int]$job.volume
        $voice.Rate = [int]$job.rate
        # 16 = SVSFIsNotXML: que el chat no pueda meter etiquetas SAPI (<silence>, <volume>...)
        [void]$voice.Speak($job.text, 16)
        Send 'DONE'
    } catch {
        Send ('ERROR|' + $_.Exception.Message)
    }
}
