# Lee lo que se está reproduciendo en Windows (lo mismo que muestra el panel de volumen):
# Spotify, YouTube en el navegador, YouTube Music, etc. Lo usa media.py ("Ahora suena").
# Escribe una línea JSON por stdout cada vez que cambia algo; termina cuando se cierra stdin
# o cuando lo mata la app.
param([int]$IntervalMs = 1500)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager, Windows.Media.Control, ContentType = WindowsRuntime]
$null = [Windows.Storage.Streams.IRandomAccessStreamWithContentType, Windows.Storage.Streams, ContentType = WindowsRuntime]

$asTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and
    $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]

function Await($op, [Type]$resultType) {
    $task = $asTaskGeneric.MakeGenericMethod($resultType).Invoke($null, @($op))
    if (-not $task.Wait(5000)) { throw 'timeout' }
    return $task.Result
}

# PowerShell no proyecta los tipos de WinRT: el stream llega como __ComObject y hay que
# convertirlo con AsStreamForRead llamado por reflexión.
$asStreamForRead = [System.IO.WindowsRuntimeStreamExtensions].GetMethod(
    'AsStreamForRead', [Type[]]@([Windows.Storage.Streams.IInputStream]))

function Read-Thumbnail($ref) {
    if ($null -eq $ref) { return '' }
    try {
        $stream = Await ($ref.OpenReadAsync()) ([Windows.Storage.Streams.IRandomAccessStreamWithContentType])
        $net = $asStreamForRead.Invoke($null, @($stream))
        $ms = New-Object System.IO.MemoryStream
        $net.CopyTo($ms)
        $net.Dispose()
        $bytes = $ms.ToArray()
        if ($bytes.Length -lt 8 -or $bytes.Length -gt 600KB) { return '' }
        $type = if ($bytes[0] -eq 0x89 -and $bytes[1] -eq 0x50) { 'image/png' } else { 'image/jpeg' }
        return "data:$type;base64," + [Convert]::ToBase64String($bytes)
    } catch { return '' }
}

$manager = Await ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager]::RequestAsync()) `
    ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager])

$last = ''
$sentThumbs = @{}
while ($true) {
    $sessions = @()
    $err = ''
    $refs = @{}
    try {
        $currentId = ''
        $currentSession = $manager.GetCurrentSession()
        if ($null -ne $currentSession) { $currentId = $currentSession.SourceAppUserModelId }
        foreach ($s in $manager.GetSessions()) {
            $info = $s.GetPlaybackInfo()
            $props = Await ($s.TryGetMediaPropertiesAsync()) ([Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties])
            $tl = $s.GetTimelineProperties()
            $key = "$($s.SourceAppUserModelId)|$($props.Title)|$($props.Artist)"
            $refs[$key] = $props.Thumbnail
            $sessions += @{
                app      = $s.SourceAppUserModelId
                title    = $props.Title
                artist   = $props.Artist
                album    = $props.AlbumTitle
                status   = $info.PlaybackStatus.ToString()
                position = [int]$tl.Position.TotalSeconds
                duration = [int]$tl.EndTime.TotalSeconds
                updated  = $tl.LastUpdatedTime.ToUnixTimeMilliseconds()
                current  = ($s.SourceAppUserModelId -eq $currentId)
                key      = $key
            }
        }
    } catch {
        $err = $_.Exception.Message
    }
    # Portadas: una sola vez por tema (es lo más pesado de leer y de mandar)
    foreach ($key in $refs.Keys) {
        if (-not $sentThumbs.ContainsKey($key)) {
            if ($sentThumbs.Count -gt 100) { $sentThumbs.Clear() }
            $sentThumbs[$key] = $true
            $data = Read-Thumbnail $refs[$key]
            [Console]::Out.WriteLine((@{ type = 'thumb'; key = $key; data = $data } | ConvertTo-Json -Compress))
        }
    }
    # "updated" cambia aunque no pase nada (Spotify lo renueva en pausa): no cuenta como cambio
    $compare = @($sessions | ForEach-Object { "$($_.key)|$($_.status)|$($_.position)|$($_.duration)|$($_.current)" }) -join ';'
    $compare += "|$err"
    if ($compare -ne $last) {
        $last = $compare
        $json = @{ type = 'state'; sessions = @($sessions); error = $err; now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() } |
            ConvertTo-Json -Depth 4 -Compress
        [Console]::Out.WriteLine($json)
    }
    [Console]::Out.Flush()
    Start-Sleep -Milliseconds $IntervalMs
}
