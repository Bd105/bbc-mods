param(
    [string]$RadioDir = (Split-Path -Parent $PSScriptRoot)
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

try {
    $RadioDir = $RadioDir.Trim().Trim('"')
    if (-not [string]::IsNullOrWhiteSpace($RadioDir)) {
        try { $RadioDir = [System.IO.Path]::GetFullPath($RadioDir) } catch {}
    }
    $RadioDir = $RadioDir.TrimEnd('\', '/')
    if (-not (Test-Path -LiteralPath $RadioDir)) {
        New-Item -ItemType Directory -Path $RadioDir -Force | Out-Null
    }
    $IniPath = Join-Path $RadioDir 'stations.ini'
    $script:YtHttpClient = $null
    $script:YtDlgState = $null
    $script:ToolStatusChecked = $false

    Add-Type -AssemblyName PresentationFramework
    Add-Type -AssemblyName PresentationCore
    Add-Type -AssemblyName WindowsBase
    Add-Type -AssemblyName System.Windows.Forms
    Add-Type -AssemblyName System.Net.Http

# ----------------------------------------------------------------------------
# INI Loader & Clean Writer (strictly Free Spotify Web Player / Desktop + YouTube + Folders + Streams)
# ----------------------------------------------------------------------------

function Get-DefaultSettings {
    return [ordered]@{
        volume            = 70
        play_on_foot      = 0
        duck_in_cutscenes = 1
        pause_in_menu     = 1
        notify_track_foot     = 1
        notify_track_vehicle  = 1
        notify_volume_foot    = 1
        notify_volume_vehicle = 1
        shuffle           = 1
        radio_clock       = 1
        ytdlp_path        = ''
        ffmpeg_path       = ''
    }
}

function Load-RadioConfig {
    $settings = Get-DefaultSettings
    $extraSettings = [ordered]@{}
    $stations = New-Object System.Collections.Generic.List[object]

    if (Test-Path -LiteralPath $IniPath) {
        $section = ''
        $cur = $null
        $lines = [System.IO.File]::ReadAllLines($IniPath, [System.Text.Encoding]::UTF8)
        foreach ($raw in $lines) {
            if ($null -eq $raw) { continue }
            $line = $raw.Trim()
            if ([string]::IsNullOrWhiteSpace($line) -or $line.StartsWith(';') -or $line.StartsWith('#')) {
                continue
            }
            if ($line.StartsWith('[') -and $line.EndsWith(']')) {
                if ($null -ne $cur) { $stations.Add($cur); $cur = $null }
                $section = $line.Substring(1, $line.Length - 2).Trim()
                if ($section.ToLowerInvariant().StartsWith('station.')) {
                    $id = $section.Substring(8).Trim()
                    $cur = [PSCustomObject]@{
                        Id      = $id
                        Name    = $id
                        Type    = 'spotify'
                        Target  = ''
                        Shuffle = $true
                        IsAutoFolder = $false
                    }
                }
                continue
            }
            $eq = $line.IndexOf('=')
            if ($eq -lt 1) { continue }
            $k = $line.Substring(0, $eq).Trim().ToLowerInvariant()
            $v = $line.Substring($eq + 1).Trim()

            if ($section -ieq 'settings') {
                switch ($k) {
                    'volume'            { $n = 70; if ([int]::TryParse($v, [ref]$n)) { $settings.volume = [Math]::Max(10, [Math]::Min(100, $n)) } }
                    'play_on_foot'      { $settings.play_on_foot      = if ($v -in @('1','true','yes','on')) { 1 } else { 0 } }
                    'duck_in_cutscenes' { $settings.duck_in_cutscenes = if ($v -in @('1','true','yes','on')) { 1 } else { 0 } }
                    'pause_in_menu'     { $settings.pause_in_menu     = if ($v -in @('1','true','yes','on')) { 1 } else { 0 } }
                    'notify_track_foot'     { $settings.notify_track_foot     = if ($v -in @('1','true','yes','on')) { 1 } else { 0 } }
                    'notify_track_vehicle'  { $settings.notify_track_vehicle  = if ($v -in @('1','true','yes','on')) { 1 } else { 0 } }
                    'notify_volume_foot'    { $settings.notify_volume_foot    = if ($v -in @('1','true','yes','on')) { 1 } else { 0 } }
                    'notify_volume_vehicle' { $settings.notify_volume_vehicle = if ($v -in @('1','true','yes','on')) { 1 } else { 0 } }
                    'shuffle'           { $settings.shuffle           = if ($v -in @('1','true','yes','on')) { 1 } else { 0 } }
                    'radio_clock'       { $settings.radio_clock       = if ($v -in @('1','true','yes','on')) { 1 } else { 0 } }
                    'ytdlp_path'        { $settings.ytdlp_path        = $v }
                    'ffmpeg_path'       { $settings.ffmpeg_path       = $v }
                    default             { $extraSettings[$k]          = $v }
                }
            } elseif ($null -ne $cur) {
                switch ($k) {
                    'name'    { if ($v) { $cur.Name = $v } }
                    'type'    { $cur.Type = $v.ToLowerInvariant() }
                    'url'     { $cur.Target = $v }
                    'path'    { $cur.Target = $v }
                    'folder'  { $cur.Target = $v }
                    'shuffle' { $cur.Shuffle = ($v -in @('1','true','yes','on')) }
                    'icon'    { $cur | Add-Member -NotePropertyName Icon -NotePropertyValue $v -Force }
                    'logo'    { $cur | Add-Member -NotePropertyName Icon -NotePropertyValue $v -Force }
                }
            }
        }
        if ($null -ne $cur) { $stations.Add($cur) }
    }

    # Like the mod: only a missing stations.ini gets the built-in Spotify station (users may remove it).
    if (-not (Test-Path -LiteralPath $IniPath) -and -not ($stations | Where-Object { $_.Type -eq 'spotify' })) {
        $stations.Insert(0, [PSCustomObject]@{
            Id = 'spotify'; Name = 'Spotify'; Type = 'spotify'; Target = 'Free Spotify Web Player / Desktop'; Shuffle = $true; IsAutoFolder = $false
        })
    }

    # Discover auto-folders containing audio files (recursively up to 3 levels deep, excluding 'tools'/'cache'/'icons')
    $audioExts = @('.mp3','.wav','.flac','.m4a','.aac','.ogg','.wma','.opus')
    $explicitFolders = @($stations | Where-Object { $_.Type -eq 'folder' -and -not [string]::IsNullOrWhiteSpace([string]$_.Target) } | ForEach-Object { ([string]$_.Target).ToLowerInvariant() })
    foreach ($dir in @(Get-ChildItem -LiteralPath $RadioDir -Directory -ErrorAction SilentlyContinue)) {
        if ($dir.Name -ieq 'tools' -or $dir.Name -ieq 'cache' -or $dir.Name -ieq 'icons') { continue }
        if ($explicitFolders -contains $dir.FullName.ToLowerInvariant() -or $explicitFolders -contains $dir.Name.ToLowerInvariant()) { continue }
        $firstAudio = Get-ChildItem -LiteralPath $dir.FullName -File -Recurse -Depth 3 -ErrorAction SilentlyContinue |
            Where-Object { $audioExts -contains $_.Extension.ToLowerInvariant() } |
            Select-Object -First 1
        if ($null -ne $firstAudio) {
            $stations.Add([PSCustomObject]@{
                Id = ('folder_' + ($dir.Name -replace '[^a-zA-Z0-9_]', '_').ToLowerInvariant())
                Name = $dir.Name
                Type = 'folder'
                Target = $dir.FullName
                Shuffle = $true
                IsAutoFolder = $true
            })
        }
    }

    return [PSCustomObject]@{ Settings = $settings; ExtraSettings = $extraSettings; Stations = $stations }
}

function Save-RadioConfig($cfg) {
    $sb = New-Object System.Text.StringBuilder
    [void]$sb.AppendLine('; ============================================================================')
    [void]$sb.AppendLine('; the Xbox title Custom Radio & Free Spotify Mod - stations.ini')
    [void]$sb.AppendLine('; Managed by Edit-Radio-Stations.cmd (safe to edit here too!)')
    [void]$sb.AppendLine('; ============================================================================')
    [void]$sb.AppendLine('')
    [void]$sb.AppendLine('[settings]')
    [void]$sb.AppendLine("volume = $($cfg.Settings.volume)")
    [void]$sb.AppendLine("play_on_foot = $($cfg.Settings.play_on_foot)")
    [void]$sb.AppendLine("duck_in_cutscenes = $($cfg.Settings.duck_in_cutscenes)")
    [void]$sb.AppendLine("pause_in_menu = $($cfg.Settings.pause_in_menu)")
    [void]$sb.AppendLine("notify_track_foot = $($cfg.Settings.notify_track_foot)")
    [void]$sb.AppendLine("notify_track_vehicle = $($cfg.Settings.notify_track_vehicle)")
    [void]$sb.AppendLine("notify_volume_foot = $($cfg.Settings.notify_volume_foot)")
    [void]$sb.AppendLine("notify_volume_vehicle = $($cfg.Settings.notify_volume_vehicle)")
    [void]$sb.AppendLine("shuffle = $($cfg.Settings.shuffle)")
    [void]$sb.AppendLine("radio_clock = $($cfg.Settings.radio_clock)")
    [void]$sb.AppendLine("ytdlp_path = $($cfg.Settings.ytdlp_path)")
    [void]$sb.AppendLine("ffmpeg_path = $($cfg.Settings.ffmpeg_path)")
    if ($null -ne $cfg.ExtraSettings) {
        foreach ($ek in $cfg.ExtraSettings.Keys) {
            [void]$sb.AppendLine("$ek = $($cfg.ExtraSettings[$ek])")
        }
    }

    $usedIds = @{}
    foreach ($st in $cfg.Stations) {
        if ($st.IsAutoFolder) { continue }
        $id = ($st.Id -replace '[^a-zA-Z0-9_]', '_').ToLowerInvariant()
        if ([string]::IsNullOrWhiteSpace($id)) { $id = 'station' }
        $base = $id; $n = 2
        while ($usedIds.ContainsKey($id)) { $id = "${base}_${n}"; $n++ }
        $usedIds[$id] = $true

        [void]$sb.AppendLine('')
        [void]$sb.AppendLine("[station.$id]")
        [void]$sb.AppendLine("name = $($st.Name)")
        [void]$sb.AppendLine("type = $($st.Type)")
        switch ($st.Type) {
            'youtube' {
                [void]$sb.AppendLine("url = $($st.Target)")
                [void]$sb.AppendLine("shuffle = $(if ($st.Shuffle) { 1 } else { 0 })")
            }
            'stream' {
                [void]$sb.AppendLine("url = $($st.Target)")
            }
            'folder' {
                [void]$sb.AppendLine("path = $($st.Target)")
                [void]$sb.AppendLine("shuffle = $(if ($st.Shuffle) { 1 } else { 0 })")
            }
        }
        # Keep a hand-written `icon = <URL or path>` (not editable in this GUI yet).
        $iconProp = $st.PSObject.Properties['Icon']
        if ($null -ne $iconProp -and -not [string]::IsNullOrWhiteSpace([string]$iconProp.Value)) {
            [void]$sb.AppendLine("icon = $($iconProp.Value)")
        }
    }

    [System.IO.File]::WriteAllText($IniPath, $sb.ToString(), (New-Object System.Text.UTF8Encoding($false)))
}

function Find-ToolExe([string]$exeName, [string]$configuredPath = '') {
    try {
        if (-not [string]::IsNullOrWhiteSpace($configuredPath) -and (Test-Path -LiteralPath $configuredPath -ErrorAction SilentlyContinue)) {
            return $configuredPath
        }
    } catch {}
    try {
        $local = Join-Path (Join-Path $RadioDir 'tools') $exeName
        if (Test-Path -LiteralPath $local) { return $local }
    } catch {}
    try {
        foreach ($dir in ($env:PATH -split ';')) {
            if ([string]::IsNullOrWhiteSpace($dir)) { continue }
            $cand = Join-Path $dir.Trim('"') $exeName
            if (Test-Path -LiteralPath $cand -ErrorAction SilentlyContinue) { return $cand }
        }
    } catch {}
    try {
        if (-not [string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
            $wingetLinks = Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Links\$exeName"
            if (Test-Path -LiteralPath $wingetLinks) { return $wingetLinks }
        }
    } catch {}
    try {
        if (-not [string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
            $wingetPkgs = Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Packages'
            if (Test-Path -LiteralPath $wingetPkgs) {
                $pkgPattern = if ($exeName -ilike '*yt-dlp*') { '*yt-dlp*' } elseif ($exeName -ilike '*ffmpeg*') { '*ffmpeg*' } else { '*' }
                foreach ($pkgDir in @(Get-ChildItem -LiteralPath $wingetPkgs -Directory -Filter $pkgPattern -ErrorAction SilentlyContinue)) {
                    $hit = Get-ChildItem -LiteralPath $pkgDir.FullName -Filter $exeName -Recurse -Depth 3 -File -ErrorAction SilentlyContinue | Select-Object -First 1
                    if ($hit) { return $hit.FullName }
                }
            }
        }
    } catch {}
    return $null
}

function Format-StationRow($st) {
    $badge = switch ($st.Type) {
        'spotify' { 'SPOTIFY FREE' }
        'youtube' { 'YOUTUBE' }
        'folder'  { 'LOCAL FOLDER' }
        'stream'  { 'WEB RADIO' }
        default   { $st.Type.ToUpperInvariant() }
    }
    $detail = switch ($st.Type) {
        'spotify' { 'Free Spotify Web Player (open.spotify.com) or Desktop App' }
        'youtube' { "$($st.Target)  $(if ($st.Shuffle) { '[Shuffle ON]' } else { '[In Order]' })" }
        'folder'  { "$($st.Target)  $(if ($st.IsAutoFolder) { '[Auto-Folder]' } else { '' })" }
        default   { $st.Target }
    }
    return [PSCustomObject]@{
        Badge   = $badge
        Name    = $st.Name
        Detail  = $detail
        Station = $st
    }
}

# ----------------------------------------------------------------------------
# Simple Input Dialog Helper (Zero-confusion Add/Edit Station popup)
# ----------------------------------------------------------------------------

function Get-YouTubeHttpClient {
    if ($null -eq $script:YtHttpClient) {
        [System.Net.ServicePointManager]::SecurityProtocol = [System.Net.SecurityProtocolType]::Tls12
        $handler = New-Object System.Net.Http.HttpClientHandler
        $handler.AutomaticDecompression = [System.Net.DecompressionMethods]::GZip -bor [System.Net.DecompressionMethods]::Deflate
        $handler.UseProxy = $false
        $client = New-Object System.Net.Http.HttpClient($handler)
        $client.Timeout = [TimeSpan]::FromSeconds(6)
        $client.DefaultRequestHeaders.TryAddWithoutValidation('User-Agent', 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)') | Out-Null
        $client.DefaultRequestHeaders.TryAddWithoutValidation('Accept-Language', 'en-US,en;q=0.9') | Out-Null
        $script:YtHttpClient = $client
    }
    return $script:YtHttpClient
}

function Normalize-YouTubeUrl([string]$rawUrl) {
    $u = $rawUrl.Trim()
    if ($u -match '^(www\.|m\.|music\.)?(youtube\.com|youtu\.be)/') {
        $u = 'https://' + $u
    }
    return $u
}

function Get-YouTubeTitleTargetUrl([string]$rawUrl) {
    $u = Normalize-YouTubeUrl $rawUrl
    if ($u -match '[?&]list=([A-Za-z0-9_-]+)') {
        $listId = $matches[1]
        if (-not $listId.StartsWith('RD')) {
            return "https://www.youtube.com/playlist?list=$listId"
        }
    }
    return $u
}

function Parse-YouTubeTitleFromPayload([string]$payload) {
    if ([string]::IsNullOrWhiteSpace($payload)) { return $null }
    $trim = $payload.TrimStart()
    if ($trim.StartsWith('{')) {
        try {
            $obj = $trim | ConvertFrom-Json
            if ($obj -and -not [string]::IsNullOrWhiteSpace($obj.title)) {
                return $obj.title.Trim()
            }
        } catch {}
    }
    if ($payload -match '<title>(.*?)</title>') {
        $t = [System.Net.WebUtility]::HtmlDecode($matches[1]).Trim()
        $t = ($t -replace '\s*-\s*YouTube(\s+Music)?\s*$', '').Trim()
        if (-not [string]::IsNullOrWhiteSpace($t) -and $t -ine 'YouTube' -and $t -ine 'YouTube Music') {
            return $t
        }
    }
    return $null
}

function Fetch-YouTubeTitleSync([string]$rawUrl) {
    try {
        $http = Get-YouTubeHttpClient
        $target = Get-YouTubeTitleTargetUrl $rawUrl
        $oembed = 'https://www.youtube.com/oembed?format=json&url=' + [System.Uri]::EscapeDataString($target)
        try {
            $json = $http.GetStringAsync($oembed).GetAwaiter().GetResult()
            $t = Parse-YouTubeTitleFromPayload $json
            if ($t) { return $t }
        } catch {}
        $html = $http.GetStringAsync($target).GetAwaiter().GetResult()
        return (Parse-YouTubeTitleFromPayload $html)
    } catch {
        return $null
    }
}

function Show-StationDialog([string]$Mode, $Existing = $null) {
    $titleText = switch ($Mode) {
        'youtube' { if ($Existing) { 'Edit YouTube Playlist Station' } else { 'Add YouTube Playlist Station' } }
        'stream'  { if ($Existing) { 'Edit Internet Radio Stream' } else { 'Add Internet Radio Stream' } }
        'folder'  { 'Add Local Music Folder Station' }
        default   { 'Edit Station' }
    }
    $urlLabel = switch ($Mode) {
        'youtube' { '1. Paste YouTube Playlist or Video Link (name auto-fills!):' }
        'stream'  { 'Paste Direct Radio Stream URL (.mp3 / Icecast / Shoutcast):' }
        'folder'  { 'Folder Name (created inside custom-radios\):' }
        default   { 'Target:' }
    }
    $urlHint = switch ($Mode) {
        'youtube' { 'Example: https://www.youtube.com/playlist?list=PL...' }
        'stream'  { 'Example: https://ice1.somafm.com/synthwave-128-mp3' }
        'folder'  { 'Example: Driving Rap (drop MP3/WAV/FLAC files inside!)' }
        default   { '' }
    }
    $nameLabel = if ($Mode -eq 'youtube') {
        '2. Station Name (auto-filled from YouTube — edit if you want):'
    } else {
        'Station Name (shown on the Xbox title Radio Wheel):'
    }

    # For YouTube, put Link FIRST so pasting immediately auto-fills Station Name below it!
    $fieldsMarkup = if ($Mode -eq 'youtube') {
@"
    <TextBlock x:Name="UrlLbl" Text="$urlLabel" Foreground="#B8B8C8" FontSize="12.5" Margin="0,0,0,5"/>
    <TextBox x:Name="UrlBox" Height="34" Padding="8,6" FontSize="13" Background="#1F1F2B" Foreground="#FFFFFF" BorderBrush="#38384D" CaretBrush="#FFFFFF"/>
    <TextBlock Text="$urlHint" Foreground="#7A7A90" FontSize="11.5" Margin="0,4,0,0"/>
    <TextBlock Text="$nameLabel" Foreground="#B8B8C8" FontSize="12.5" Margin="0,12,0,5"/>
    <DockPanel>
      <Button x:Name="FetchNowBtn" DockPanel.Dock="Right" Content="Fetch Title" Width="96" Height="34" Margin="8,0,0,0" Background="#2E2E44" Foreground="#FFFFFF" FontWeight="SemiBold" BorderThickness="0" Cursor="Hand"/>
      <TextBox x:Name="NameBox" Height="34" Padding="8,6" FontSize="13.5" Background="#1F1F2B" Foreground="#FFFFFF" BorderBrush="#38384D" CaretBrush="#FFFFFF"/>
    </DockPanel>
    <TextBlock x:Name="FetchStatusLbl" Text="Paste a YouTube link above to auto-fill the playlist or video title." Foreground="#8C8CA8" FontSize="11.5" Margin="0,5,0,0" TextWrapping="Wrap"/>
"@
    } else {
@"
    <TextBlock Text="$nameLabel" Foreground="#B8B8C8" FontSize="12.5" Margin="0,0,0,5"/>
    <TextBox x:Name="NameBox" Height="34" Padding="8,6" FontSize="13.5" Background="#1F1F2B" Foreground="#FFFFFF" BorderBrush="#38384D" CaretBrush="#FFFFFF"/>
    <TextBlock x:Name="UrlLbl" Text="$urlLabel" Foreground="#B8B8C8" FontSize="12.5" Margin="0,12,0,5"/>
    <TextBox x:Name="UrlBox" Height="34" Padding="8,6" FontSize="13" Background="#1F1F2B" Foreground="#FFFFFF" BorderBrush="#38384D" CaretBrush="#FFFFFF"/>
    <TextBlock Text="$urlHint" Foreground="#7A7A90" FontSize="11.5" Margin="0,4,0,0"/>
    <TextBlock x:Name="FetchStatusLbl" Text="" Visibility="Collapsed"/>
    <Button x:Name="FetchNowBtn" Visibility="Collapsed"/>
"@
    }

    $dlgXaml = @"
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="$titleText" Width="560" SizeToContent="Height" WindowStartupLocation="CenterOwner"
        ResizeMode="NoResize" Background="#14141C" Foreground="#F2F2F7" FontFamily="Segoe UI">
  <StackPanel Margin="22,20,22,22">
    <TextBlock Text="$titleText" FontSize="18" FontWeight="Bold" Foreground="#FFFFFF" Margin="0,0,0,14"/>
$fieldsMarkup
    <CheckBox x:Name="ShuffleChk" Content="Shuffle songs automatically" IsChecked="True" Foreground="#E5E5F0" FontSize="13" Margin="0,12,0,0"/>
    <StackPanel Orientation="Horizontal" HorizontalAlignment="Right" Margin="0,18,0,0">
      <Button x:Name="CancelBtn" Content="Cancel" Width="96" Height="34" Margin="0,0,10,0" Background="#2A2A38" Foreground="#E5E5F0" BorderThickness="0" Cursor="Hand"/>
      <Button x:Name="OkBtn" Content="Save Station" Width="124" Height="34" Background="#E94560" Foreground="#FFFFFF" FontWeight="SemiBold" BorderThickness="0" Cursor="Hand"/>
    </StackPanel>
  </StackPanel>
</Window>
"@
    $reader = New-Object System.Xml.XmlNodeReader ([xml]$dlgXaml)
    $dlg = [Windows.Markup.XamlReader]::Load($reader)
    $dlg.Owner = $Window
    $nameBox = $dlg.FindName('NameBox')
    $urlBox = $dlg.FindName('UrlBox')
    $urlLbl = $dlg.FindName('UrlLbl')
    $fetchStatusLbl = $dlg.FindName('FetchStatusLbl')
    $fetchNowBtn = $dlg.FindName('FetchNowBtn')
    $shuffleChk = $dlg.FindName('ShuffleChk')
    $okBtn = $dlg.FindName('OkBtn')
    $cancelBtn = $dlg.FindName('CancelBtn')

    if ($Mode -eq 'stream') { $shuffleChk.Visibility = 'Collapsed' }
    if ($Mode -eq 'folder') {
        $urlLbl.Visibility = 'Collapsed'
        $urlBox.Visibility = 'Collapsed'
        $shuffleChk.Visibility = 'Collapsed'
    }
    if ($null -ne $Existing) {
        $nameBox.Text = $Existing.Name
        $urlBox.Text = $Existing.Target
        $shuffleChk.IsChecked = [bool]$Existing.Shuffle
    }

    # Auto-fetch YouTube playlist / video title in ~50-250 ms via YouTube oEmbed (with gzip HTML fallback)
    # using .NET Task + UI-thread DispatcherTimer (closures explicitly bound so variables are never null!).
    $script:YtDlgState = @{
        LastAutoTitle  = if ($null -ne $Existing) { $Existing.Name.Trim() } else { '' }
        LastFetchedUrl = if ($null -ne $Existing) { Normalize-YouTubeUrl $Existing.Target } else { '' }
        Task           = $null
        TaskUrl        = ''
        IsFallback     = $false
        UrlBox         = $urlBox
        NameBox        = $nameBox
        StatusLbl      = $fetchStatusLbl
        DebounceTimer  = $null
        PollTimer      = $null
    }

    if ($Mode -eq 'youtube') {
        $pollTimer = New-Object System.Windows.Threading.DispatcherTimer
        $pollTimer.Interval = [TimeSpan]::FromMilliseconds(50)
        $script:YtDlgState.PollTimer = $pollTimer

        $pollTimer.Add_Tick({
            $st = $script:YtDlgState
            $t = $st.Task
            if ($null -eq $t) { $st.PollTimer.Stop(); return }
            if (-not $t.IsCompleted) { return }
            $st.PollTimer.Stop()

            $capturedUrl = $st.TaskUrl
            $st.Task = $null
            if ((Normalize-YouTubeUrl $st.UrlBox.Text) -ne $capturedUrl) { return }

            $ytTitle = $null
            if (-not $t.IsFaulted -and -not $t.IsCanceled) {
                $ytTitle = Parse-YouTubeTitleFromPayload $t.Result
            }

            if (-not $ytTitle -and -not $st.IsFallback) {
                # oEmbed didn't return a title (e.g. Shorts or restricted video) -> fall back to gzip HTML <title>!
                try {
                    $http = Get-YouTubeHttpClient
                    $st.IsFallback = $true
                    $st.TaskUrl = $capturedUrl
                    $st.Task = $http.GetStringAsync((Get-YouTubeTitleTargetUrl $capturedUrl))
                    $st.PollTimer.Start()
                    return
                } catch {}
            }

            if ($ytTitle) {
                $curName = $st.NameBox.Text.Trim()
                if ([string]::IsNullOrWhiteSpace($curName) -or $curName -eq $st.LastAutoTitle) {
                    $st.NameBox.Text = $ytTitle
                    $st.LastAutoTitle = $ytTitle
                    $st.StatusLbl.Text = 'Auto-filled title from YouTube! (You can still rename it if you want.)'
                    $st.StatusLbl.Foreground = [System.Windows.Media.Brushes]::LightGreen
                } else {
                    $st.StatusLbl.Text = "Detected YouTube title: '$ytTitle' (kept your custom name)."
                    $st.StatusLbl.Foreground = [System.Windows.Media.Brushes]::LightGreen
                }
            } else {
                $st.StatusLbl.Text = 'Could not auto-fetch title — just type any Station Name above.'
                $st.StatusLbl.Foreground = [System.Windows.Media.Brushes]::Orange
            }
        })

        $debounceTimer = New-Object System.Windows.Threading.DispatcherTimer
        $debounceTimer.Interval = [TimeSpan]::FromMilliseconds(150)
        $script:YtDlgState.DebounceTimer = $debounceTimer

        $debounceTimer.Add_Tick({
            $st = $script:YtDlgState
            $st.DebounceTimer.Stop()
            $u = Normalize-YouTubeUrl $st.UrlBox.Text
            if ($u -eq $st.LastFetchedUrl) { return }
            if (-not ($u -match '^https?://(www\.|m\.|music\.)?(youtube\.com|youtu\.be)/')) { return }
            $st.LastFetchedUrl = $u
            $st.IsFallback = $false
            $st.StatusLbl.Text = 'Fetching title from YouTube...'
            $st.StatusLbl.Foreground = [System.Windows.Media.Brushes]::LightSkyBlue

            try {
                $http = Get-YouTubeHttpClient
                $target = Get-YouTubeTitleTargetUrl $u
                $oembed = 'https://www.youtube.com/oembed?format=json&url=' + [System.Uri]::EscapeDataString($target)
                $st.TaskUrl = $u
                $st.Task = $http.GetStringAsync($oembed)
                $st.PollTimer.Start()
            } catch {
                $st.StatusLbl.Text = 'Could not auto-fetch title — just type any Station Name above.'
                $st.StatusLbl.Foreground = [System.Windows.Media.Brushes]::Orange
            }
        })

        $urlBox.Add_TextChanged({
            $st = $script:YtDlgState
            if ($null -eq $st -or $null -eq $st.DebounceTimer) { return }
            $st.DebounceTimer.Stop()
            $st.LastFetchedUrl = ''
            $u = Normalize-YouTubeUrl $st.UrlBox.Text
            if ($u -match '^https?://(www\.|m\.|music\.)?(youtube\.com|youtu\.be)/') {
                $st.DebounceTimer.Start()
            }
        })

        $fetchNowBtn.Add_Click({
            $st = $script:YtDlgState
            if ($null -eq $st) { return }
            $u = Normalize-YouTubeUrl $st.UrlBox.Text
            if (-not ($u -match '^https?://(www\.|m\.|music\.)?(youtube\.com|youtu\.be)/')) {
                $st.StatusLbl.Text = 'Paste a YouTube link above first!'
                $st.StatusLbl.Foreground = [System.Windows.Media.Brushes]::Orange
                return
            }
            $st.LastAutoTitle = $st.NameBox.Text.Trim()
            $st.LastFetchedUrl = ''
            $st.DebounceTimer.Stop()
            $st.DebounceTimer.Start()
        })

        $dlg.Add_Closed({
            $st = $script:YtDlgState
            if ($null -ne $st) {
                if ($null -ne $st.DebounceTimer) { $st.DebounceTimer.Stop() }
                if ($null -ne $st.PollTimer) { $st.PollTimer.Stop() }
            }
        })
    }

    $script:DialogResultObj = $null
    $cancelBtn.Add_Click({ $dlg.Close() })
    $okBtn.Add_Click({
        if ($Mode -eq 'youtube') {
            $u = Normalize-YouTubeUrl $urlBox.Text
            if (-not ($u -match '^https?://')) {
                [System.Windows.MessageBox]::Show($dlg, 'Please paste a full YouTube link starting with https://', 'Invalid Link', 'OK', 'Warning') | Out-Null
                return
            }
            $nm = $nameBox.Text.Trim()
            # If user pasted the link and clicked Save before the async fetch finished, grab the title right now!
            if ([string]::IsNullOrWhiteSpace($nm)) {
                $fetchStatusLbl.Text = 'Fetching title from YouTube...'
                $fetched = Fetch-YouTubeTitleSync $u
                if ($fetched) {
                    $nm = $fetched
                    $nameBox.Text = $fetched
                }
            }
            if ([string]::IsNullOrWhiteSpace($nm)) {
                [System.Windows.MessageBox]::Show($dlg, 'Please type a Station Name.', 'Missing Name', 'OK', 'Warning') | Out-Null
                return
            }
            $script:DialogResultObj = [PSCustomObject]@{ Name = $nm; Target = $u; Shuffle = [bool]$shuffleChk.IsChecked }
        } elseif ($Mode -eq 'stream') {
            $nm = $nameBox.Text.Trim()
            if ([string]::IsNullOrWhiteSpace($nm)) {
                [System.Windows.MessageBox]::Show($dlg, 'Please type a Station Name.', 'Missing Name', 'OK', 'Warning') | Out-Null
                return
            }
            $u = $urlBox.Text.Trim()
            if (-not ($u -match '^https?://')) {
                [System.Windows.MessageBox]::Show($dlg, 'Please paste a full stream URL starting with http:// or https://', 'Invalid URL', 'OK', 'Warning') | Out-Null
                return
            }
            $script:DialogResultObj = [PSCustomObject]@{ Name = $nm; Target = $u; Shuffle = $false }
        } else {
            $nm = $nameBox.Text.Trim()
            if ([string]::IsNullOrWhiteSpace($nm)) {
                [System.Windows.MessageBox]::Show($dlg, 'Please type a Station Name.', 'Missing Name', 'OK', 'Warning') | Out-Null
                return
            }
            $script:DialogResultObj = [PSCustomObject]@{ Name = $nm; Target = $nm; Shuffle = $true }
        }
        $dlg.Close()
    })
    $null = $dlg.ShowDialog()
    return $script:DialogResultObj
}

# ----------------------------------------------------------------------------
# Main Dark-Mode WPF Window
# ----------------------------------------------------------------------------

$xaml = @'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="the Xbox title Custom Radio &amp; Free Spotify Editor" Width="820" Height="620" MinWidth="760" MinHeight="560"
        WindowStartupLocation="CenterScreen" Background="#101017" Foreground="#F2F2F7" FontFamily="Segoe UI">
  <Window.Resources>
    <Style TargetType="Button" x:Key="PillBtn">
      <Setter Property="Foreground" Value="#FFFFFF"/>
      <Setter Property="FontWeight" Value="SemiBold"/>
      <Setter Property="FontSize" Value="13"/>
      <Setter Property="Padding" Value="14,8"/>
      <Setter Property="BorderThickness" Value="0"/>
      <Setter Property="Cursor" Value="Hand"/>
      <Setter Property="Template">
        <Setter.Value>
          <ControlTemplate TargetType="Button">
            <Border Background="{TemplateBinding Background}" CornerRadius="7" Padding="{TemplateBinding Padding}">
              <ContentPresenter HorizontalAlignment="Center" VerticalAlignment="Center"/>
            </Border>
          </ControlTemplate>
        </Setter.Value>
      </Setter>
    </Style>
  </Window.Resources>

  <Grid Margin="18">
    <Grid.RowDefinitions>
      <RowDefinition Height="Auto"/>
      <RowDefinition Height="*"/>
      <RowDefinition Height="Auto"/>
    </Grid.RowDefinitions>

    <!-- Header -->
    <DockPanel Grid.Row="0" Margin="0,0,0,14">
      <StackPanel>
        <TextBlock Text="the Xbox title CUSTOM RADIO &amp; FREE SPOTIFY" FontSize="21" FontWeight="Bold" Foreground="#FFFFFF"/>
        <TextBlock Text="Add YouTube playlists, local MP3 folders, or connect Free Spotify Web Player — no config editing required." Foreground="#9E9EB5" FontSize="12.5" Margin="0,3,0,0"/>
      </StackPanel>
      <Button x:Name="SaveTopBtn" DockPanel.Dock="Right" Content="Save All Changes" Style="{StaticResource PillBtn}" Background="#1DB954" Height="38" VerticalAlignment="Center"/>
    </DockPanel>

    <!-- Tabs -->
    <TabControl Grid.Row="1" Background="#161622" BorderBrush="#2A2A3D" Padding="12">
      <TabControl.Resources>
        <Style TargetType="TabItem">
          <Setter Property="Background" Value="#1E1E2E"/>
          <Setter Property="Foreground" Value="#B4B4C8"/>
          <Setter Property="FontSize" Value="13.5"/>
          <Setter Property="FontWeight" Value="SemiBold"/>
          <Setter Property="Padding" Value="16,9"/>
          <Setter Property="Template">
            <Setter.Value>
              <ControlTemplate TargetType="TabItem">
                <Border Name="Bd" Background="{TemplateBinding Background}" CornerRadius="6,6,0,0" Margin="0,0,4,0" Padding="{TemplateBinding Padding}">
                  <ContentPresenter ContentSource="Header"/>
                </Border>
                <ControlTemplate.Triggers>
                  <Trigger Property="IsSelected" Value="True">
                    <Setter TargetName="Bd" Property="Background" Value="#2D2D44"/>
                    <Setter Property="Foreground" Value="#FFFFFF"/>
                  </Trigger>
                </ControlTemplate.Triggers>
              </ControlTemplate>
            </Setter.Value>
          </Setter>
        </Style>
      </TabControl.Resources>

      <!-- TAB 1: My Radio Stations -->
      <TabItem Header="My Radio Stations">
        <Grid Margin="6">
          <Grid.RowDefinitions>
            <RowDefinition Height="Auto"/>
            <RowDefinition Height="*"/>
            <RowDefinition Height="Auto"/>
            <RowDefinition Height="Auto"/>
          </Grid.RowDefinitions>

          <!-- Add Buttons Bar -->
          <WrapPanel Grid.Row="0" Margin="0,0,0,12">
            <Button x:Name="AddYtBtn" Content="+ Add YouTube Playlist" Style="{StaticResource PillBtn}" Background="#E52D27" Margin="0,0,10,6"/>
            <Button x:Name="AddFolderBtn" Content="+ Add Local Music Folder" Style="{StaticResource PillBtn}" Background="#9B30FF" Margin="0,0,10,6"/>
            <Button x:Name="AddStreamBtn" Content="+ Add Internet Radio" Style="{StaticResource PillBtn}" Background="#0096C7" Margin="0,0,10,6"/>
            <Button x:Name="OpenDirBtn" Content="Open Folder" Style="{StaticResource PillBtn}" Background="#2E2E42" Margin="0,0,0,6"/>
          </WrapPanel>

          <!-- Station List -->
          <ListView x:Name="StationList" Grid.Row="1" Background="#12121C" Foreground="#FFFFFF" BorderBrush="#2A2A3D" FontSize="13">
            <ListView.View>
              <GridView>
                <GridViewColumn Header="Type" Width="125" DisplayMemberBinding="{Binding Badge}"/>
                <GridViewColumn Header="Station Name (Radio Wheel)" Width="205" DisplayMemberBinding="{Binding Name}"/>
                <GridViewColumn Header="Playlist / Folder / Source" Width="400" DisplayMemberBinding="{Binding Detail}"/>
              </GridView>
            </ListView.View>
          </ListView>

          <!-- Edit / Delete Row -->
          <StackPanel Grid.Row="2" Orientation="Horizontal" Margin="0,10,0,8">
            <Button x:Name="EditBtn" Content="Edit Selected" Style="{StaticResource PillBtn}" Background="#363650" Margin="0,0,10,0"/>
            <Button x:Name="RemoveBtn" Content="Remove Selected" Style="{StaticResource PillBtn}" Background="#6B2230" Margin="0,0,14,0"/>
            <TextBlock x:Name="HintLbl" Text="Tip: After saving, you can reload live in the game via Pause -> Mod Settings -> Custom Radio -> Reload Stations." Foreground="#8C8CA4" VerticalAlignment="Center" FontSize="12"/>
          </StackPanel>

          <!-- YouTube Tools Checker -->
          <Border Grid.Row="3" Background="#1D1D2B" CornerRadius="7" Padding="12,9">
            <DockPanel>
              <Button x:Name="InstallToolsBtn" DockPanel.Dock="Right" Content="Install YouTube Tools" Style="{StaticResource PillBtn}" Background="#D97706" Visibility="Collapsed"/>
              <StackPanel VerticalAlignment="Center">
                <TextBlock Text="YouTube Playlist Tools Status (yt-dlp + ffmpeg):" FontWeight="SemiBold" FontSize="12.5" Foreground="#E5E5F0"/>
                <TextBlock x:Name="ToolsStatusLbl" Text="Checking..." FontSize="12" Foreground="#9E9EB5" Margin="0,2,0,0"/>
              </StackPanel>
            </DockPanel>
          </Border>
        </Grid>
      </TabItem>

      <!-- TAB 2: Free Spotify Web Player Guide -->
      <TabItem Header="Free Spotify Guide (Web Player)">
        <ScrollViewer VerticalScrollBarVisibility="Auto" Margin="6">
          <StackPanel Margin="4">
            <Border Background="#132A1C" BorderBrush="#1DB954" BorderThickness="1" CornerRadius="8" Padding="16" Margin="0,0,0,14">
              <StackPanel>
                <TextBlock Text="Works with a 100% FREE Spotify Account — Zero Setup, No Password or API Key!" FontSize="15.5" FontWeight="Bold" Foreground="#1ED760"/>
                <TextBlock Text="Works with BOTH the Free Spotify Web Player (Chrome, Edge, Brave, Firefox, Opera) AND the Free Spotify Desktop app." Foreground="#D7F5E1" FontSize="13" Margin="0,4,0,0" TextWrapping="Wrap"/>
              </StackPanel>
            </Border>

            <TextBlock Text="Step-by-Step Setup (takes 30 seconds):" FontSize="15" FontWeight="Bold" Foreground="#FFFFFF" Margin="0,0,0,10"/>

            <Border Background="#1D1D2B" CornerRadius="7" Padding="14" Margin="0,0,0,10">
              <StackPanel>
                <TextBlock Text="1. Open Free Spotify Web Player in your browser" FontWeight="Bold" FontSize="13.5" Foreground="#FFFFFF"/>
                <TextBlock Text="Click the green button below to open https://open.spotify.com in Chrome, Edge, Brave, or Firefox, and log in with your free Spotify account. (If you prefer the free Spotify Desktop app, just open it instead!)" Foreground="#C5C5D6" FontSize="12.5" Margin="0,4,0,8" TextWrapping="Wrap"/>
                <StackPanel Orientation="Horizontal">
                  <Button x:Name="OpenSpotifyWebBtn" Content="Open Spotify Free Web Player (open.spotify.com)" Style="{StaticResource PillBtn}" Background="#1DB954" Margin="0,0,10,0"/>
                  <Button x:Name="TestSpotifyBtn" Content="Check If Spotify Is Running" Style="{StaticResource PillBtn}" Background="#2E2E42"/>
                </StackPanel>
                <TextBlock x:Name="SpotifyTestLbl" Text="" Foreground="#1ED760" FontSize="12.5" Margin="0,6,0,0"/>
              </StackPanel>
            </Border>

            <Border Background="#1D1D2B" CornerRadius="7" Padding="14" Margin="0,0,0,10">
              <StackPanel>
                <TextBlock Text="2. Start a playlist or song once" FontWeight="Bold" FontSize="13.5" Foreground="#FFFFFF"/>
                <TextBlock Text="Click Play on any playlist, album, or radio mix in Spotify Web Player (you can press Pause right after). This registers Spotify with Windows Media Controls so the Xbox title can see the song name, artist, and control play/pause/volume." Foreground="#C5C5D6" FontSize="12.5" Margin="0,4,0,0" TextWrapping="Wrap"/>
              </StackPanel>
            </Border>

            <Border Background="#1D1D2B" CornerRadius="7" Padding="14" Margin="0,0,0,10">
              <StackPanel>
                <TextBlock Text="3. Keep that tab open &amp; unmuted, then tune in-game!" FontWeight="Bold" FontSize="13.5" Foreground="#FFFFFF"/>
                <TextBlock Text="Leave the Spotify browser tab open in the background (make sure the browser tab isn't muted). Jump into the game, get in any car, open the Radio Wheel, and pick the green Spotify icon! Volume matching, auto-pause when leaving your car, and ducking during phone calls &amp; cutscenes all happen automatically." Foreground="#C5C5D6" FontSize="12.5" Margin="0,4,0,0" TextWrapping="Wrap"/>
              </StackPanel>
            </Border>

            <Border Background="#231D17" CornerRadius="7" Padding="12">
              <TextBlock Text="Good to know about Free Spotify: Spotify's free tier limits how many songs you can skip per hour, and Previous Track may restart the current song instead of going back — that's normal for Free Spotify accounts." Foreground="#E8C99B" FontSize="12" TextWrapping="Wrap"/>
            </Border>
          </StackPanel>
        </ScrollViewer>
      </TabItem>

      <!-- TAB 3: Radio Settings -->
      <TabItem Header="Radio Settings">
        <StackPanel Margin="12">
          <TextBlock Text="Default Radio Volume:" FontSize="14" FontWeight="SemiBold" Foreground="#FFFFFF"/>
          <DockPanel Margin="0,6,0,16">
            <TextBlock x:Name="VolValLbl" DockPanel.Dock="Right" Text="70%" FontSize="15" FontWeight="Bold" Foreground="#1ED760" Width="54" TextAlignment="Right"/>
            <Slider x:Name="VolSlider" Minimum="10" Maximum="100" TickFrequency="10" IsSnapToTickEnabled="True" Value="70"/>
          </DockPanel>

          <CheckBox x:Name="OnFootChk" Content="Headphones Mode (keep music playing even when you get out of your car)" Foreground="#E5E5F0" FontSize="13.5" Margin="0,0,0,10"/>
          <CheckBox x:Name="DuckChk" Content="Auto-Duck Volume during Lucia phone calls, NPC dialogue &amp; cutscenes (Recommended)" Foreground="#E5E5F0" FontSize="13.5" Margin="0,0,0,10"/>
          <CheckBox x:Name="PauseMenuChk" Content="Auto-Pause music while the Xbox title Pause Menu is open" Foreground="#E5E5F0" FontSize="13.5" Margin="0,0,0,10"/>
          <CheckBox x:Name="NotifyTrackFootChk" Content="Show the new track's title &amp; artist on foot (Headphones Mode)" Foreground="#E5E5F0" FontSize="13.5" Margin="0,0,0,10"/>
          <CheckBox x:Name="NotifyTrackVehicleChk" Content="Show the new track's title &amp; artist in vehicles" Foreground="#E5E5F0" FontSize="13.5" Margin="0,0,0,10"/>
          <CheckBox x:Name="NotifyVolumeFootChk" Content="Show the volume after RB + R3 on foot (Headphones Mode)" Foreground="#E5E5F0" FontSize="13.5" Margin="0,0,0,10"/>
          <CheckBox x:Name="NotifyVolumeVehicleChk" Content="Show the volume after RB + R3 in vehicles" Foreground="#E5E5F0" FontSize="13.5" Margin="0,0,0,10"/>
          <CheckBox x:Name="ShuffleChk" Content="Shuffle local music folders automatically" Foreground="#E5E5F0" FontSize="13.5" Margin="0,0,0,10"/>
          <CheckBox x:Name="ClockChk" Content="Radio Clock (jump into local folder songs mid-track like a live radio broadcast)" Foreground="#E5E5F0" FontSize="13.5" Margin="0,0,0,18"/>

          <TextBlock Text="Remember to click 'Save All Changes' in the top right when finished." Foreground="#9E9EB5" FontSize="12.5"/>
        </StackPanel>
      </TabItem>
    </TabControl>

    <!-- Status Footer -->
    <DockPanel Grid.Row="2" Margin="0,12,0,0">
      <TextBlock x:Name="StatusLbl" Text="Ready." Foreground="#9E9EB5" FontSize="12.5" VerticalAlignment="Center"/>
      <TextBlock x:Name="PathLbl" DockPanel.Dock="Right" Text="" Foreground="#6C6C84" FontSize="11.5" VerticalAlignment="Center"/>
    </DockPanel>
  </Grid>
</Window>
'@

$reader = New-Object System.Xml.XmlNodeReader ([xml]$xaml)
$Window = [Windows.Markup.XamlReader]::Load($reader)

$StationList     = $Window.FindName('StationList')
$AddYtBtn        = $Window.FindName('AddYtBtn')
$AddFolderBtn    = $Window.FindName('AddFolderBtn')
$AddStreamBtn    = $Window.FindName('AddStreamBtn')
$OpenDirBtn      = $Window.FindName('OpenDirBtn')
$EditBtn         = $Window.FindName('EditBtn')
$RemoveBtn       = $Window.FindName('RemoveBtn')
$SaveTopBtn      = $Window.FindName('SaveTopBtn')
$ToolsStatusLbl  = $Window.FindName('ToolsStatusLbl')
$InstallToolsBtn = $Window.FindName('InstallToolsBtn')
$OpenSpotifyWebBtn = $Window.FindName('OpenSpotifyWebBtn')
$TestSpotifyBtn  = $Window.FindName('TestSpotifyBtn')
$SpotifyTestLbl  = $Window.FindName('SpotifyTestLbl')
$VolSlider       = $Window.FindName('VolSlider')
$VolValLbl       = $Window.FindName('VolValLbl')
$OnFootChk       = $Window.FindName('OnFootChk')
$DuckChk         = $Window.FindName('DuckChk')
$PauseMenuChk    = $Window.FindName('PauseMenuChk')
$NotifyTrackFootChk     = $Window.FindName('NotifyTrackFootChk')
$NotifyTrackVehicleChk  = $Window.FindName('NotifyTrackVehicleChk')
$NotifyVolumeFootChk    = $Window.FindName('NotifyVolumeFootChk')
$NotifyVolumeVehicleChk = $Window.FindName('NotifyVolumeVehicleChk')
$ShuffleChk      = $Window.FindName('ShuffleChk')
$ClockChk        = $Window.FindName('ClockChk')
$StatusLbl       = $Window.FindName('StatusLbl')
$PathLbl         = $Window.FindName('PathLbl')

$PathLbl.Text = $IniPath
$script:Cfg = Load-RadioConfig

function Update-ToolsStatus {
    $yt = Find-ToolExe 'yt-dlp.exe' ([string]$script:Cfg.Settings.ytdlp_path)
    $ff = Find-ToolExe 'ffmpeg.exe' ([string]$script:Cfg.Settings.ffmpeg_path)
    if ($yt -and $ff) {
        $ToolsStatusLbl.Text = "Ready! Both yt-dlp.exe and ffmpeg.exe were found automatically."
        $ToolsStatusLbl.Foreground = [System.Windows.Media.Brushes]::LightGreen
        $InstallToolsBtn.Visibility = 'Collapsed'
    } else {
        $missing = @()
        if (-not $yt) { $missing += 'yt-dlp.exe' }
        if (-not $ff) { $missing += 'ffmpeg.exe' }
        $ToolsStatusLbl.Text = "Missing: $($missing -join ', ') (needed only for YouTube playlists)."
        $ToolsStatusLbl.Foreground = [System.Windows.Media.Brushes]::Orange
        $InstallToolsBtn.Visibility = 'Visible'
    }
    $script:ToolStatusChecked = $true
}

function Refresh-UI {
    $StationList.Items.Clear()
    foreach ($st in $script:Cfg.Stations) {
        [void]$StationList.Items.Add((Format-StationRow $st))
    }
    $VolSlider.Value        = [double]$script:Cfg.Settings.volume
    $VolValLbl.Text         = "$($script:Cfg.Settings.volume)%"
    $OnFootChk.IsChecked    = ($script:Cfg.Settings.play_on_foot -eq 1)
    $DuckChk.IsChecked      = ($script:Cfg.Settings.duck_in_cutscenes -eq 1)
    $PauseMenuChk.IsChecked = ($script:Cfg.Settings.pause_in_menu -eq 1)
    $NotifyTrackFootChk.IsChecked     = ($script:Cfg.Settings.notify_track_foot -eq 1)
    $NotifyTrackVehicleChk.IsChecked  = ($script:Cfg.Settings.notify_track_vehicle -eq 1)
    $NotifyVolumeFootChk.IsChecked    = ($script:Cfg.Settings.notify_volume_foot -eq 1)
    $NotifyVolumeVehicleChk.IsChecked = ($script:Cfg.Settings.notify_volume_vehicle -eq 1)
    $ShuffleChk.IsChecked   = ($script:Cfg.Settings.shuffle -eq 1)
    $ClockChk.IsChecked     = ($script:Cfg.Settings.radio_clock -eq 1)

    if ($script:ToolStatusChecked) {
        Update-ToolsStatus
    }
}

function Sync-SettingsFromUI {
    $script:Cfg.Settings.volume            = [int][Math]::Round($VolSlider.Value)
    $script:Cfg.Settings.play_on_foot      = if ($OnFootChk.IsChecked) { 1 } else { 0 }
    $script:Cfg.Settings.duck_in_cutscenes = if ($DuckChk.IsChecked) { 1 } else { 0 }
    $script:Cfg.Settings.pause_in_menu     = if ($PauseMenuChk.IsChecked) { 1 } else { 0 }
    $script:Cfg.Settings.notify_track_foot     = if ($NotifyTrackFootChk.IsChecked) { 1 } else { 0 }
    $script:Cfg.Settings.notify_track_vehicle  = if ($NotifyTrackVehicleChk.IsChecked) { 1 } else { 0 }
    $script:Cfg.Settings.notify_volume_foot    = if ($NotifyVolumeFootChk.IsChecked) { 1 } else { 0 }
    $script:Cfg.Settings.notify_volume_vehicle = if ($NotifyVolumeVehicleChk.IsChecked) { 1 } else { 0 }
    $script:Cfg.Settings.shuffle           = if ($ShuffleChk.IsChecked) { 1 } else { 0 }
    $script:Cfg.Settings.radio_clock       = if ($ClockChk.IsChecked) { 1 } else { 0 }
}

$VolSlider.Add_ValueChanged({
    $VolValLbl.Text = "$([int][Math]::Round($VolSlider.Value))%"
})

$AddYtBtn.Add_Click({
    $res = Show-StationDialog 'youtube'
    if ($null -ne $res) {
        $id = 'yt_' + (($res.Name -replace '[^a-zA-Z0-9]+', '_').Trim('_').ToLowerInvariant())
        if ($id.Length -gt 24) { $id = $id.Substring(0, 24) }
        $script:Cfg.Stations.Add([PSCustomObject]@{
            Id = $id; Name = $res.Name; Type = 'youtube'; Target = $res.Target; Shuffle = $res.Shuffle; IsAutoFolder = $false
        })
        Sync-SettingsFromUI
        Save-RadioConfig $script:Cfg
        Refresh-UI
        $StatusLbl.Text = "Added YouTube station '$($res.Name)' and saved stations.ini!"
    }
})

$AddFolderBtn.Add_Click({
    $choice = [System.Windows.MessageBox]::Show(
        $Window,
        "Do you already have a folder of MP3/WAV/FLAC/M4A songs on your PC?`n`n- Click YES to pick an existing music folder anywhere on your PC.`n- Click NO to create a new empty folder inside custom-radios\ to drop songs into.",
        'Add Local Music Station',
        'YesNoCancel',
        'Question'
    )
    if ($choice -eq 'Cancel') { return }
    if ($choice -eq 'Yes') {
        $fbd = New-Object System.Windows.Forms.FolderBrowserDialog
        $fbd.Description = 'Select your folder containing MP3, WAV, FLAC, M4A, AAC, or OGG songs:'
        $fbd.ShowNewFolderButton = $true
        if ($fbd.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK -and -not [string]::IsNullOrWhiteSpace($fbd.SelectedPath)) {
            $picked = $fbd.SelectedPath
            $folderName = Split-Path -Leaf $picked
            if ([string]::IsNullOrWhiteSpace($folderName)) { $folderName = 'My Music' }
            $id = 'folder_' + (($folderName -replace '[^a-zA-Z0-9]+', '_').Trim('_').ToLowerInvariant())
            if ($id.Length -gt 24) { $id = $id.Substring(0, 24) }
            $script:Cfg.Stations.Add([PSCustomObject]@{
                Id = $id; Name = $folderName; Type = 'folder'; Target = $picked; Shuffle = $true; IsAutoFolder = $false
            })
            Sync-SettingsFromUI
            Save-RadioConfig $script:Cfg
            Refresh-UI
            $StatusLbl.Text = "Added local music folder '$folderName' ($picked) and saved stations.ini!"
        }
        return
    }
    $res = Show-StationDialog 'folder'
    if ($null -ne $res) {
        $safeFolder = ($res.Name -replace '[<>:"/\\|?*]', '_').Trim()
        if ([string]::IsNullOrWhiteSpace($safeFolder)) { $safeFolder = 'My Music' }
        $targetDir = Join-Path $RadioDir $safeFolder
        New-Item -ItemType Directory -Path $targetDir -Force | Out-Null
        Start-Process explorer.exe $targetDir
        $StatusLbl.Text = "Created '$safeFolder' folder! Drop your MP3/WAV/FLAC songs into the window that just opened."
        [System.Windows.MessageBox]::Show(
            $Window,
            "Created folder:`n$targetDir`n`nDrop your MP3, WAV, FLAC, or M4A music files into it and it will automatically appear as a Radio Station on next game launch!",
            'Folder Ready',
            'OK',
            'Information'
        ) | Out-Null
        $script:Cfg = Load-RadioConfig
        Refresh-UI
    }
})

$AddStreamBtn.Add_Click({
    $res = Show-StationDialog 'stream'
    if ($null -ne $res) {
        $id = 'stream_' + (($res.Name -replace '[^a-zA-Z0-9]+', '_').Trim('_').ToLowerInvariant())
        if ($id.Length -gt 24) { $id = $id.Substring(0, 24) }
        $script:Cfg.Stations.Add([PSCustomObject]@{
            Id = $id; Name = $res.Name; Type = 'stream'; Target = $res.Target; Shuffle = $false; IsAutoFolder = $false
        })
        Sync-SettingsFromUI
        Save-RadioConfig $script:Cfg
        Refresh-UI
        $StatusLbl.Text = "Added Internet Radio station '$($res.Name)' and saved stations.ini!"
    }
})

$OpenDirBtn.Add_Click({
    Start-Process explorer.exe $RadioDir
})

$EditBtn.Add_Click({
    $sel = $StationList.SelectedItem
    if ($null -eq $sel) {
        $StatusLbl.Text = 'Select a station first to edit it.'
        return
    }
    $st = $sel.Station
    if ($st.Type -eq 'spotify') {
        [System.Windows.MessageBox]::Show($Window, "The built-in Spotify station works automatically with Free Spotify Web Player (open.spotify.com) and Spotify Desktop.`n`nSee the 'Free Spotify Guide (Web Player)' tab for setup steps!", 'Spotify Station', 'OK', 'Information') | Out-Null
        return
    }
    if ($st.Type -eq 'folder') {
        if (Test-Path $st.Target) { Start-Process explorer.exe $st.Target }
        return
    }
    $res = Show-StationDialog $st.Type $st
    if ($null -ne $res) {
        $st.Name = $res.Name
        $st.Target = $res.Target
        $st.Shuffle = $res.Shuffle
        Sync-SettingsFromUI
        Save-RadioConfig $script:Cfg
        Refresh-UI
        $StatusLbl.Text = "Updated '$($st.Name)' and saved stations.ini!"
    }
})

$RemoveBtn.Add_Click({
    $sel = $StationList.SelectedItem
    if ($null -eq $sel) {
        $StatusLbl.Text = 'Select a station first to remove it.'
        return
    }
    $st = $sel.Station
    if ($st.IsAutoFolder) {
        [System.Windows.MessageBox]::Show($Window, "This station comes from a folder inside custom-radios\:`n$($st.Target)`n`nTo remove it, delete or move that folder.", 'Auto-Detected Folder', 'OK', 'Information') | Out-Null
        return
    }
    $ans = [System.Windows.MessageBox]::Show($Window, "Remove station '$($st.Name)'?", 'Remove Station', 'YesNo', 'Question')
    if ($ans -eq 'Yes') {
        [void]$script:Cfg.Stations.Remove($st)
        Sync-SettingsFromUI
        Save-RadioConfig $script:Cfg
        Refresh-UI
        $StatusLbl.Text = "Removed '$($st.Name)' and saved stations.ini!"
    }
})

$SaveTopBtn.Add_Click({
    Sync-SettingsFromUI
    Save-RadioConfig $script:Cfg
    $StatusLbl.Text = "Saved stations.ini! (If the Xbox title is open: Pause -> Mod Settings -> Custom Radio -> Reload Stations)"
    [System.Windows.MessageBox]::Show($Window, "Saved your stations and settings!`n`nIf the Xbox title is already running, open Pause Menu -> Mod Settings -> Custom Radio -> Reload Stations to apply immediately.", 'Saved', 'OK', 'Information') | Out-Null
})

$InstallToolsBtn.Add_Click({
    $StatusLbl.Text = 'Opening installer window for yt-dlp and ffmpeg via winget...'
    Start-Process cmd.exe -ArgumentList '/k winget install --id yt-dlp.yt-dlp -e --accept-package-agreements --accept-source-agreements && winget install --id Gyan.FFmpeg -e --accept-package-agreements --accept-source-agreements && echo. && echo Done! Close this window and click Save or reopen the Radio Editor.'
})

$OpenSpotifyWebBtn.Add_Click({
    Start-Process 'https://open.spotify.com'
})

$TestSpotifyBtn.Add_Click({
    $spProc = Get-Process -Name 'Spotify' -ErrorAction SilentlyContinue
    $browsers = Get-Process -Name 'chrome','msedge','brave','firefox','opera','vivaldi','arc','zen' -ErrorAction SilentlyContinue |
        Where-Object { $_.MainWindowTitle -and ($_.MainWindowTitle -match '(?i)spotify' -or $_.MainWindowTitle -match '\u2022') }
    if ($spProc) {
        $SpotifyTestLbl.Text = 'Detected Spotify Desktop running! Just press Play once on any song and tune to Spotify in the game.'
        $SpotifyTestLbl.Foreground = [System.Windows.Media.Brushes]::LightGreen
    } elseif ($browsers) {
        $bNames = ($browsers | Select-Object -ExpandProperty ProcessName -Unique) -join ', '
        $SpotifyTestLbl.Text = "Detected Spotify Web Player tab open in $bNames! Press Play once on any song and tune to Spotify in the game."
        $SpotifyTestLbl.Foreground = [System.Windows.Media.Brushes]::LightGreen
    } else {
        $SpotifyTestLbl.Text = 'Spotify not detected yet — open https://open.spotify.com in your browser (or open Spotify Desktop) and press Play on a song!'
        $SpotifyTestLbl.Foreground = [System.Windows.Media.Brushes]::Orange
    }
})

    $Window.Add_ContentRendered({
        $Window.WindowState = 'Normal'
        $Window.Topmost = $true
        $Window.Activate() | Out-Null
        $Window.Topmost = $false
        $Window.Focus() | Out-Null
        Update-ToolsStatus
    })

    Refresh-UI
    $null = $Window.ShowDialog()
} catch {
    $errText = "Radio Editor error: $($_.Exception.Message)`r`n$($_.ScriptStackTrace)"
    try { [Console]::Error.WriteLine($errText) } catch {}
    try {
        $logFile = Join-Path (Join-Path $RadioDir 'tools') 'editor-last.log'
        [System.IO.File]::AppendAllText($logFile, "$errText`r`n", (New-Object System.Text.UTF8Encoding($false)))
    } catch {}
    try {
        [System.Windows.MessageBox]::Show("Radio Editor error:`n$($_.Exception.Message)", 'the Xbox title Custom Radio Editor', 'OK', 'Error') | Out-Null
    } catch {
        try {
            Add-Type -AssemblyName System.Windows.Forms -ErrorAction SilentlyContinue
            [System.Windows.Forms.MessageBox]::Show("Radio Editor error:`n$($_.Exception.Message)", 'the Xbox title Custom Radio Editor') | Out-Null
        } catch {}
    }
    exit 1
}
