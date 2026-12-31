# GeoDUO Windows Installer
# Downloads the latest GeoDUO release for Windows x86_64, verifies SHA-256,
# and installs geoduo.exe into %LOCALAPPDATA%\Programs\GeoDUO.

$ErrorActionPreference = "Stop"
$Repo = "Pronojit2001/geoduo"
$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\GeoDUO"

Write-Host "Fetching latest GeoDUO release from $Repo..."
$Release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest"
$Tag = $Release.tag_name
$ExeAsset = $Release.assets | Where-Object { $_.name -eq "geoduo.exe" } | Select-Object -First 1
$SumAsset = $Release.assets | Where-Object { $_.name -eq "SHA256SUMS.txt" } | Select-Object -First 1

if (-not $ExeAsset -or -not $SumAsset) {
    throw "Release $Tag is missing geoduo.exe or SHA256SUMS.txt."
}

$Tmp = Join-Path $env:TEMP "geoduo-install-$Tag"
New-Item -ItemType Directory -Force -Path $Tmp | Out-Null
$ExePath = Join-Path $Tmp "geoduo.exe"
$SumPath = Join-Path $Tmp "SHA256SUMS.txt"

Invoke-WebRequest -Uri $ExeAsset.browser_download_url -OutFile $ExePath
Invoke-WebRequest -Uri $SumAsset.browser_download_url -OutFile $SumPath

$ExpectedLine = Get-Content $SumPath | Where-Object { $_ -match "\sgeoduo\.exe$" } | Select-Object -First 1
if (-not $ExpectedLine) {
    throw "Could not find checksum for geoduo.exe in SHA256SUMS.txt."
}
$Expected = ($ExpectedLine -split "\s+")[0].ToLower()
$Actual = (Get-FileHash $ExePath -Algorithm SHA256).Hash.ToLower()

if ($Expected -ne $Actual) {
    throw "SHA-256 mismatch! Expected $Expected, got $Actual."
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
Copy-Item $ExePath (Join-Path $InstallDir "geoduo.exe") -Force
Remove-Item -Recurse -Force $Tmp

Write-Host "Installed GeoDUO $Tag to $InstallDir\geoduo.exe (SHA-256 verified)."
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($UserPath -notlike "*$InstallDir*") {
    [Environment]::SetEnvironmentVariable("Path", "$UserPath;$InstallDir", "User")
    Write-Host "Added $InstallDir to your User PATH."
}
if ($env:Path -notlike "*$InstallDir*") {
    $env:Path = "$env:Path;$InstallDir"
}
Write-Host "Ready! Run 'geoduo doctor' to verify your setup."
