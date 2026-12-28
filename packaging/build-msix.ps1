# Builds the Microsoft Store package from hush.exe.
# Usage (from the repo root):
#   cargo build --release; powershell -File packaging\build-msix.ps1
#   cargo build --release --target aarch64-pc-windows-msvc; powershell -File packaging\build-msix.ps1 -Arch arm64
param([ValidateSet('x64', 'arm64')][string]$Arch = 'x64')
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent

# Version: Cargo.toml's x.y.z becomes x.y.z.0 (the Store needs the last part to be 0).
$ver = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(\d+\.\d+\.\d+)"').Matches[0].Groups[1].Value + '.0'

$id = Get-Content "$PSScriptRoot\store-identity.json" -Raw | ConvertFrom-Json
$name = if ($id.Name) { $id.Name } else { 'Hush.TestBuild' }
$publisher = if ($id.Publisher) { $id.Publisher } else { 'CN=Hush Test' }
$pubDisplay = if ($id.PublisherDisplayName) { $id.PublisherDisplayName } else { 'Hush (test build)' }
$display = if ($id.DisplayName) { $id.DisplayName } else { 'Hush' }
if (-not $id.Name) { Write-Warning 'store-identity.json is empty: building a TEST package that the Store will reject.' }

$layout = "$root\target\msix-layout"
Remove-Item $layout -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory "$layout\Assets" | Out-Null
$exe = if ($Arch -eq 'arm64') { "$root\target\aarch64-pc-windows-msvc\release\hush.exe" } else { "$root\target\release\hush.exe" }
if (-not (Test-Path $exe)) { throw "$exe not found: build it first." }
Copy-Item $exe $layout
# Tile and Store logos, drawn from Hush's own icon (assets\hush.ico).
Add-Type -AssemblyName System.Drawing
$ico = New-Object System.Drawing.Icon("$root\assets\hush.ico", 256, 256)
$src = $ico.ToBitmap()
function Save-Logo($file, $w, $h, $size) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)
    $x = [int](($w - $size) / 2); $y = [int](($h - $size) / 2)
    $g.DrawImage($src, $x, $y, $size, $size)
    $g.Dispose()
    $bmp.Save("$layout\Assets\$file", [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}
Save-Logo 'Square44x44Logo.png' 44 44 44
Save-Logo 'StoreLogo.png' 50 50 50
Save-Logo 'Square150x150Logo.png' 150 150 104
Save-Logo 'Wide310x150Logo.png' 310 150 104
$src.Dispose(); $ico.Dispose()

$xml = Get-Content "$PSScriptRoot\AppxManifest.xml" -Raw
$esc = { param($s) [System.Security.SecurityElement]::Escape($s) }
$xml = $xml.Replace('__NAME__', (& $esc $name)).Replace('__PUBLISHER__', (& $esc $publisher)).
             Replace('__PUBLISHER_DISPLAY_NAME__', (& $esc $pubDisplay)).Replace('__DISPLAY_NAME__', (& $esc $display)).
             Replace('__VERSION__', $ver).Replace('__ARCH__', $Arch)
Set-Content "$layout\AppxManifest.xml" $xml -Encoding UTF8

# makeappx.exe comes with the Windows SDK (installed on GitHub's Windows runners).
$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" | Sort-Object FullName -Descending | Select-Object -First 1
if (-not $makeappx) { throw 'makeappx.exe not found: install the Windows 10/11 SDK.' }
# x64 keeps the name it always had; the ARM64 package gets "-arm64".
$suffix = if ($Arch -eq 'arm64') { '-arm64' } else { '' }
$out = "$root\target\HushPopups-Store-$ver$suffix.msix"
& $makeappx.FullName pack /d $layout /p $out /o
if ($LASTEXITCODE -ne 0) { throw "makeappx failed ($LASTEXITCODE)" }
Write-Host "Built $out"
