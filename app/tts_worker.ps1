# Worker de TTS para Streamer Hub.
# Al arrancar lista las voces y salidas de audio SAPI; después lee trabajos por stdin
# (una línea = JSON en base64 con voice/output/volume/rate/text y, opcional, file) y habla cada uno
# (con file, lo graba a ese .wav en vez de reproducirlo).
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

# Las líneas se leen con $input y no con [Console]::In.ReadLine(): con -File, PowerShell también lee
# la entrada estándar por su lado y, lanzado desde la app (QProcess), ReadLine solo veía el primer
# trabajo: los siguientes quedaban esperando para siempre (la voz "se trababa" después de la primera).
foreach ($line in $input) {
    if (-not $line) { continue }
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
        if ($job.file) {
            # A un .wav en vez de a la placa (Personajes IA: lo reproduce el overlay de OBS)
            $format = New-Object -ComObject SAPI.SpAudioFormat
            $format.Type = 22  # SAFT22kHz16BitMono
            $stream = New-Object -ComObject SAPI.SpFileStream
            $stream.Format = $format
            $stream.Open($job.file, 3, $false)  # 3 = SSFMCreateForWrite
            # Una voz SAPI nueva para cada archivo: la de siempre queda intacta (reusarla con un
            # archivo ya cerrado puede trabar el trabajo siguiente)
            $fileVoice = New-Object -ComObject SAPI.SpVoice
            $fileVoice.Voice = $voice.Voice
            $fileVoice.Volume = $voice.Volume
            $fileVoice.Rate = $voice.Rate
            $fileVoice.AudioOutputStream = $stream
            try {
                [void]$fileVoice.Speak($job.text, 16)
            } finally {
                $stream.Close()
                [void][Runtime.InteropServices.Marshal]::ReleaseComObject($fileVoice)
                [void][Runtime.InteropServices.Marshal]::ReleaseComObject($stream)
            }
        } else {
            # 16 = SVSFIsNotXML: que el chat no pueda meter etiquetas SAPI (<silence>, <volume>...)
            [void]$voice.Speak($job.text, 16)
        }
        Send 'DONE'
    } catch {
        Send ('ERROR|' + $_.Exception.Message)
    }
}
