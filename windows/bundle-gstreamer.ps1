param(
    [string]$GstRoot = $env:GSTREAMER_1_0_ROOT_MSVC_X86_64,
    [string]$BuildDir = "target\release",
    [string]$OutDir = "dist\windows\soundscape-desktop",
    [switch]$NativeOnly
)

$ErrorActionPreference = "Stop"

if (-not $GstRoot) {
    throw "Set GSTREAMER_1_0_ROOT_MSVC_X86_64 or pass -GstRoot"
}

$gstBin = Join-Path $GstRoot "bin"
$gstPluginsSrc = Join-Path $GstRoot "lib\gstreamer-1.0"
if (-not (Test-Path $gstBin) -or -not (Test-Path $gstPluginsSrc)) {
    throw "Expected GStreamer bin/plugins under '$GstRoot'"
}

$desktopExe = Join-Path $BuildDir "soundscape-desktop.exe"
$windowExe = Join-Path $BuildDir "soundscape-window.exe"
$nativeExe = Join-Path $BuildDir "soundscape-native.exe"
$hasNative = Test-Path $nativeExe

if ($NativeOnly) {
    if (-not $hasNative) {
        throw "Expected built executable in '$BuildDir': $nativeExe"
    }
} elseif (-not (Test-Path $desktopExe) -or -not (Test-Path $windowExe)) {
    throw "Expected built executables in '$BuildDir'"
}

if (Test-Path $OutDir) {
    Remove-Item -Recurse -Force $OutDir
}
$pluginsOut = Join-Path $OutDir "gstreamer-plugins"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
New-Item -ItemType Directory -Force -Path $pluginsOut | Out-Null

if ($NativeOnly) {
    Copy-Item -Force $nativeExe (Join-Path $OutDir "soundscape-native.exe")
} else {
    Copy-Item -Force $desktopExe (Join-Path $OutDir "soundscape-desktop.exe")
    Copy-Item -Force $windowExe (Join-Path $OutDir "soundscape-window.exe")
    if ($hasNative) {
        Copy-Item -Force $nativeExe (Join-Path $OutDir "soundscape-native.exe")
    }
}

$requiredPlugins = @(
    "gstcoreelements.dll",
    "gstplayback.dll",
    "gsttypefindfunctions.dll",
    "gstaudioconvert.dll",
    "gstaudioresample.dll",
    "gstaudiorate.dll",
    "gstvolume.dll",
    "gstautodetect.dll",
    "gstequalizer.dll",
    "gstspectrum.dll",
    "gstsoup.dll",
    "gstflac.dll",
    "gstmpg123.dll",
    "gstogg.dll",
    "gstvorbis.dll",
    "gstopus.dll",
    "gstisomp4.dll",
    "gstwavparse.dll",
    "gstaudioparsers.dll",
    "gstid3demux.dll",
    "gstapetag.dll",
    "gstaudiotestsrc.dll",
    "gstreplaygain.dll",
    "gstgio.dll"
)

foreach ($plugin in $requiredPlugins) {
    $src = Join-Path $gstPluginsSrc $plugin
    if (-not (Test-Path $src)) {
        throw "Required GStreamer plugin not found: $src"
    }
    Copy-Item -Force $src (Join-Path $pluginsOut $plugin)
}

$audioSinks = @("gstwasapi2.dll", "gstwasapi.dll", "gstdirectsound.dll")
$sinkCount = 0
foreach ($sink in $audioSinks) {
    $src = Join-Path $gstPluginsSrc $sink
    if (Test-Path $src) {
        Copy-Item -Force $src (Join-Path $pluginsOut $sink)
        $sinkCount++
    }
}
if ($sinkCount -eq 0) {
    throw "No Windows GStreamer audio sink found under '$gstPluginsSrc'"
}

$optionalPlugins = @("gstlibav.dll")
foreach ($plugin in $optionalPlugins) {
    $src = Join-Path $gstPluginsSrc $plugin
    if (Test-Path $src) {
        Copy-Item -Force $src (Join-Path $pluginsOut $plugin)
    }
}

function Read-AsciiZ {
    param(
        [byte[]]$Bytes,
        [int]$Offset
    )
    if ($Offset -lt 0 -or $Offset -ge $Bytes.Length) {
        return $null
    }
    $end = $Offset
    while ($end -lt $Bytes.Length -and $Bytes[$end] -ne 0) {
        $end++
    }
    if ($end -eq $Offset) {
        return $null
    }
    return [System.Text.Encoding]::ASCII.GetString($Bytes, $Offset, $end - $Offset)
}

function Get-PeImports {
    param([string]$Path)

    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -lt 0x40 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) {
        return @()
    }
    $peOff = [BitConverter]::ToInt32($bytes, 0x3C)
    if ($peOff -lt 0 -or ($peOff + 24) -gt $bytes.Length) {
        return @()
    }
    if ($bytes[$peOff] -ne 0x50 -or $bytes[$peOff + 1] -ne 0x45 -or $bytes[$peOff + 2] -ne 0 -or $bytes[$peOff + 3] -ne 0) {
        return @()
    }

    $coffOff = $peOff + 4
    $numSections = [BitConverter]::ToUInt16($bytes, $coffOff + 2)
    $optSize = [BitConverter]::ToUInt16($bytes, $coffOff + 16)
    $optOff = $coffOff + 20
    if (($optOff + $optSize) -gt $bytes.Length -or $optSize -lt 112) {
        return @()
    }

    $magic = [BitConverter]::ToUInt16($bytes, $optOff)
    if ($magic -ne 0x20B) {
        return @()
    }

    $numDirs = [BitConverter]::ToUInt32($bytes, $optOff + 108)
    $dirBase = $optOff + 112

    $secStart = $optOff + $optSize
    $sections = @()
    for ($i = 0; $i -lt $numSections; $i++) {
        $sOff = $secStart + ($i * 40)
        if (($sOff + 40) -gt $bytes.Length) {
            break
        }
        $sections += [PSCustomObject]@{
            VirtualSize = [BitConverter]::ToUInt32($bytes, $sOff + 8)
            VirtualAddress = [BitConverter]::ToUInt32($bytes, $sOff + 12)
            SizeOfRawData = [BitConverter]::ToUInt32($bytes, $sOff + 16)
            PointerToRawData = [BitConverter]::ToUInt32($bytes, $sOff + 20)
        }
    }

    $rvaToOffset = {
        param([uint32]$Rva)
        if ($Rva -eq 0) {
            return -1
        }
        foreach ($sec in $sections) {
            if ($sec.PointerToRawData -eq 0 -or $sec.SizeOfRawData -eq 0) {
                continue
            }
            $span = [Math]::Min($sec.SizeOfRawData, [Math]::Max($sec.VirtualSize, $sec.SizeOfRawData))
            if ($Rva -ge $sec.VirtualAddress -and $Rva -lt ($sec.VirtualAddress + $span)) {
                return [int]($sec.PointerToRawData + ($Rva - $sec.VirtualAddress))
            }
        }
        return -1
    }

    $names = [System.Collections.Generic.List[string]]::new()

    # Standard Import Directory (DataDirectory[1])
    if ($numDirs -gt 1) {
        $impRva = [BitConverter]::ToUInt32($bytes, $dirBase + 8)
        $impOff = & $rvaToOffset $impRva
        if ($impOff -ge 0) {
            while (($impOff + 20) -le $bytes.Length) {
                $nameRva = [BitConverter]::ToUInt32($bytes, $impOff + 12)
                $firstThunk = [BitConverter]::ToUInt32($bytes, $impOff + 16)
                if ($nameRva -eq 0 -and $firstThunk -eq 0) {
                    break
                }
                $nameOff = & $rvaToOffset $nameRva
                $dll = Read-AsciiZ -Bytes $bytes -Offset $nameOff
                if ($dll) {
                    $names.Add($dll)
                }
                $impOff += 20
            }
        }
    }

    # Delay-Load Import Directory (DataDirectory[13])
    if ($numDirs -gt 13) {
        $delayRva = [BitConverter]::ToUInt32($bytes, $dirBase + (13 * 8))
        $delayOff = & $rvaToOffset $delayRva
        if ($delayOff -ge 0) {
            while (($delayOff + 32) -le $bytes.Length) {
                $dllNameRva = [BitConverter]::ToUInt32($bytes, $delayOff + 4)
                $iatRva = [BitConverter]::ToUInt32($bytes, $delayOff + 12)
                if ($dllNameRva -eq 0 -and $iatRva -eq 0) {
                    break
                }
                $nameOff = & $rvaToOffset $dllNameRva
                $dll = Read-AsciiZ -Bytes $bytes -Offset $nameOff
                if ($dll) {
                    $names.Add($dll)
                }
                $delayOff += 32
            }
        }
    }

    return $names
}

$queue = [System.Collections.Generic.Queue[string]]::new()
$copied = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)

if ($NativeOnly) {
    $queue.Enqueue((Join-Path $OutDir "soundscape-native.exe"))
} else {
    $queue.Enqueue((Join-Path $OutDir "soundscape-desktop.exe"))
    $queue.Enqueue((Join-Path $OutDir "soundscape-window.exe"))
    if ($hasNative) {
        $queue.Enqueue((Join-Path $OutDir "soundscape-native.exe"))
    }
}
foreach ($plugin in Get-ChildItem -Path $pluginsOut -Filter "*.dll") {
    $queue.Enqueue($plugin.FullName)
}

# gstsoup loads soup-3.0 dynamically via g_module_open instead of a static PE import.
foreach ($dynamicDll in @("soup-3.0-0.dll", "libsoup-3.0-0.dll")) {
    $src = Join-Path $gstBin $dynamicDll
    if ((Test-Path $src) -and $copied.Add($dynamicDll)) {
        $dst = Join-Path $OutDir $dynamicDll
        Copy-Item -Force $src $dst
        $queue.Enqueue($dst)
    }
}

while ($queue.Count -gt 0) {
    $binary = $queue.Dequeue()
    foreach ($dep in Get-PeImports -Path $binary) {
        $src = Join-Path $gstBin $dep
        if ((Test-Path $src) -and $copied.Add($dep)) {
            $dst = Join-Path $OutDir $dep
            Copy-Item -Force $src $dst
            $queue.Enqueue($dst)
        }
    }
}

if (-not (Test-Path (Join-Path $OutDir "gstreamer-1.0-0.dll"))) {
    throw "Expected gstreamer-1.0-0.dll was not bundled into '$OutDir'"
}

$files = Get-ChildItem -Path $OutDir -Recurse -File
$totalMb = [Math]::Round(($files | Measure-Object -Property Length -Sum).Sum / 1MB, 1)
Write-Host "Bundled $($files.Count) files ($totalMb MB) into $OutDir"
