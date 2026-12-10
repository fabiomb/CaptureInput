<#
.SYNOPSIS
    Downloads the optional portable AI Pack (ONNX Runtime DirectML + DirectML.dll + segmentation models)
    into CaptureInput's `ai\` directory without requiring administrator privileges.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\scripts\fetch-ai-pack.ps1
    powershell -ExecutionPolicy Bypass -File .\scripts\fetch-ai-pack.ps1 -OutDir .\ai
#>
[CmdletBinding()]
param(
    [string]$OutDir = ".\target\release\ai",
    [string]$OrtDirectMlVersion = "1.20.1",
    [string]$DirectMlVersion = "1.15.4"
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$ResolvedOut = [System.IO.Path]::GetFullPath((Join-Path (Get-Location) $OutDir))
if (-not (Test-Path $OutDir)) {
    New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
    $ResolvedOut = (Resolve-Path $OutDir).Path
} else {
    $ResolvedOut = (Resolve-Path $OutDir).Path
}
$ModelsDir = Join-Path $ResolvedOut "models"
New-Item -ItemType Directory -Path $ModelsDir -Force | Out-Null

$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("captureinput_aipack_" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $TempDir -Force | Out-Null

Add-Type -AssemblyName System.IO.Compression.FileSystem

function Download-File {
    param([string]$Url, [string]$Dest)
    Write-Host "Downloading $Url ..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri $Url -OutFile $Dest -UseBasicParsing
}

function Extract-EntryFromZip {
    param([string]$ZipPath, [string]$EntrySuffix, [string]$DestFile)
    $zip = [System.IO.Compression.ZipFile]::OpenRead($ZipPath)
    try {
        $entry = $zip.Entries | Where-Object { $_.FullName -like "*$EntrySuffix" } | Select-Object -First 1
        if (-not $entry) {
            throw "Entry matching '$EntrySuffix' not found in $ZipPath"
        }
        [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $DestFile, $true)
    } finally {
        $zip.Dispose()
    }
}

try {
    # 1. Microsoft.ML.OnnxRuntime.DirectML -> onnxruntime.dll
    $OrtPkgUrl = "https://www.nuget.org/api/v2/package/Microsoft.ML.OnnxRuntime.DirectML/$OrtDirectMlVersion"
    $OrtZip = Join-Path $TempDir "ort_dml.zip"
    Download-File -Url $OrtPkgUrl -Dest $OrtZip
    Extract-EntryFromZip -ZipPath $OrtZip -EntrySuffix "runtimes/win-x64/native/onnxruntime.dll" -DestFile (Join-Path $ResolvedOut "onnxruntime.dll")

    # 2. Microsoft.AI.DirectML -> DirectML.dll
    $DmlPkgUrl = "https://www.nuget.org/api/v2/package/Microsoft.AI.DirectML/$DirectMlVersion"
    $DmlZip = Join-Path $TempDir "dml.zip"
    Download-File -Url $DmlPkgUrl -Dest $DmlZip
    Extract-EntryFromZip -ZipPath $DmlZip -EntrySuffix "bin/x64-win/DirectML.dll" -DestFile (Join-Path $ResolvedOut "DirectML.dll")

    # 3. RobustVideoMatting FP16 (recommended GPU model)
    $RvmUrl = "https://github.com/PeterL1n/RobustVideoMatting/releases/download/v1.0.0/rvm_mobilenetv3_fp16.onnx"
    $RvmDest = Join-Path $ModelsDir "rvm_mobilenetv3_fp16.onnx"
    Download-File -Url $RvmUrl -Dest $RvmDest

    # 4. MediaPipe Selfie Segmentation Landscape (lightweight 256x144 fallback/CPU model)
    $MpUrl = "https://huggingface.co/webml/models-moved/resolve/a8545349f0d689aa8c4ef768d7d19bd17d64f018/selfie-segmentation-landscape_.onnx"
    $MpDest = Join-Path $ModelsDir "selfie_segmentation_landscape.onnx"
    try {
        Download-File -Url $MpUrl -Dest $MpDest
    } catch {
        Write-Warning "Could not download selfie_segmentation_landscape.onnx from primary mirror ($_). RVM FP16 is ready."
    }

    Write-Host ""
    Write-Host "AI Pack installed successfully in: $ResolvedOut" -ForegroundColor Green
    Get-ChildItem -Path $ResolvedOut -Recurse -File | ForEach-Object {
        $mb = [math]::Round($_.Length / 1MB, 2)
        Write-Host ("  - {0} ({1} MB)" -f $_.FullName, $mb)
    }
} finally {
    if (Test-Path $TempDir) {
        Remove-Item -Path $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
