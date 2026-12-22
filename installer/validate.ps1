# Installs installer/fehrust-*-windows-<arch>-setup.exe silently, checks the
# result, uninstalls it and checks that nothing is left. Run from the repository
# root by ci.yml (arm64) and release.yml. Meant for CI runners: it changes the
# current user's PATH and file associations, and removes an installed fehrust.
param([Parameter(Mandatory)][ValidateSet("x86_64", "arm64")][string]$Arch)
$ErrorActionPreference = "Stop"
if (-not $env:RUNNER_TEMP) { throw "RUNNER_TEMP is not set; run this on a CI runner." }

$installer = Get-ChildItem "installer\fehrust-*-windows-${Arch}-setup.exe" |
  Select-Object -First 1
if ($null -eq $installer) {
  throw "Installer executable was not produced."
}

$installDir = Join-Path $env:RUNNER_TEMP "fehrust-installer-test"
$installLog = Join-Path $env:RUNNER_TEMP "fehrust-installer-test.log"
if (Test-Path $installDir) {
  Remove-Item $installDir -Recurse -Force
}

$install = Start-Process -FilePath $installer.FullName -Wait -PassThru `
  -ArgumentList @(
    "/VERYSILENT",
    "/SUPPRESSMSGBOXES",
    "/NORESTART",
    "/DIR=$installDir",
    "/LOG=$installLog"
  )
if ($install.ExitCode -ne 0) {
  throw "Installer exited with code $($install.ExitCode). See $installLog."
}

$exe = Join-Path $installDir "fehrust.exe"
$readme = Join-Path $installDir "README.md"
$libmpv = Join-Path $installDir "libmpv-2.dll"
$lgpl = Join-Path $installDir "licenses\LGPL-2.1.txt"
$uninstaller = Join-Path $installDir "unins000.exe"
foreach ($path in @($exe, $readme, $libmpv, $lgpl, $uninstaller)) {
  if (-not (Test-Path $path -PathType Leaf)) {
    throw "Expected installed file was not found: $path"
  }
}

$help = Start-Process -FilePath $exe -ArgumentList "--help" `
  -Wait -PassThru -NoNewWindow
if ($help.ExitCode -ne 0) {
  throw "Installed executable --help exited with code $($help.ExitCode)."
}
# The installed copy must decode images, not only start.
$listed = & $exe --list (Resolve-Path tests/fixtures/test_1x1.png).Path
if ($LASTEXITCODE -ne 0 -or -not ($listed -match "\s1x1\s")) {
  throw "Installed executable could not decode a PNG: $listed"
}

$openCommand = (Get-ItemProperty `
  "HKCU:\Software\Classes\Applications\fehrust.exe\shell\open\command").'(default)'
if ($openCommand -notlike "*$exe*%1*") {
  throw "File-open command was not registered correctly: $openCommand"
}

foreach ($extension in @(".jpg", ".jpeg", ".png", ".bmp", ".gif", ".tif", ".tiff", ".webp", ".heic", ".heif", ".avif", ".ico", ".svg", ".jxl", ".raw", ".cr2", ".nef", ".arw", ".dng", ".mp4", ".m4v", ".mov", ".mkv", ".webm", ".avi", ".wmv", ".flv", ".mpg", ".mpeg", ".ts", ".m2ts", ".3gp")) {
  $openWith = "HKCU:\Software\Classes\$extension\OpenWithList\fehrust.exe"
  if (-not (Test-Path $openWith)) {
    throw "File association was not registered for $extension."
  }
}
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (-not (($userPath -split ";" | ForEach-Object { $_.TrimEnd("\") }) -contains $installDir.TrimEnd("\"))) {
  throw "The installation directory was not added to the user PATH."
}
$environmentKey = Get-Item "HKCU:\Environment"
if ($environmentKey.GetValueNames() -contains "Path") {
  $pathKind = $environmentKey.GetValueKind("Path")
  if ($pathKind -ne [Microsoft.Win32.RegistryValueKind]::ExpandString) {
    throw "The user PATH is $pathKind after install; it must stay REG_EXPAND_SZ so entries like %USERPROFILE% expand."
  }
}

$uninstall = Start-Process -FilePath $uninstaller -ArgumentList @(
  "/VERYSILENT",
  "/SUPPRESSMSGBOXES",
  "/NORESTART"
) -Wait -PassThru
if ($uninstall.ExitCode -ne 0) {
  throw "Uninstaller exited with code $($uninstall.ExitCode)."
}

if (Test-Path $installDir) {
  throw "Installation directory still exists after uninstall: $installDir"
}
foreach ($path in @(
  "HKCU:\Software\Classes\Applications\fehrust.exe\shell\open\command",
  "HKCU:\Software\Classes\Applications\fehrust.exe\DefaultIcon"
)) {
  if (Test-Path $path) {
    $properties = Get-ItemProperty $path
    if ($properties.PSObject.Properties.Name -contains "(default)") {
      throw "Application registry value still exists after uninstall: $path"
    }
  }
}
foreach ($extension in @(".jpg", ".jpeg", ".png", ".bmp", ".gif", ".tif", ".tiff", ".webp", ".heic", ".heif", ".avif", ".ico", ".svg", ".jxl", ".raw", ".cr2", ".nef", ".arw", ".dng", ".mp4", ".m4v", ".mov", ".mkv", ".webm", ".avi", ".wmv", ".flv", ".mpg", ".mpeg", ".ts", ".m2ts", ".3gp")) {
  $openWith = "HKCU:\Software\Classes\$extension\OpenWithList\fehrust.exe"
  if (Test-Path $openWith) {
    throw "File association registry key still exists for $extension."
  }
}
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if (($userPath -split ";" | ForEach-Object { $_.TrimEnd("\") }) -contains $installDir.TrimEnd("\")) {
  throw "The installation directory remains in the user PATH."
}
$environmentKey = Get-Item "HKCU:\Environment"
if ($environmentKey.GetValueNames() -contains "Path") {
  $pathKind = $environmentKey.GetValueKind("Path")
  if ($pathKind -ne [Microsoft.Win32.RegistryValueKind]::ExpandString) {
    throw "The user PATH is $pathKind after uninstall; it must stay REG_EXPAND_SZ so entries like %USERPROFILE% expand."
  }
}
