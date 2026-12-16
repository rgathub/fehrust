# Downloads the libmpv-2.dll pinned in third_party/libmpv.lock and the licence
# files of the libraries in it into target/release, verifying both SHA-256s.
# -RequireSource (releases) also requires the published corresponding source.
param([switch]$RequireSource)
$ErrorActionPreference = "Stop"
$lock = @{}
foreach ($line in Get-Content third_party/libmpv.lock) {
  if ($line -match '^\s*([a-z0-9_]+)=(.*)$') { $lock[$Matches[1]] = $Matches[2].Trim() }
}
$keys = @("url", "sha256", "licenses_url", "licenses_sha256")
if ($RequireSource) { $keys += @("source_url", "source_sha256") }
foreach ($key in $keys) {
  if (-not $lock[$key] -or $lock[$key] -like "PENDING*") {
    throw "third_party/libmpv.lock has no value for $key. Run the 'libmpv' workflow, then copy the values from its run summary into the lock file."
  }
}
New-Item -ItemType Directory -Force target/release | Out-Null

function Get-Verified($url, $sha256, $path) {
  Invoke-WebRequest -Uri $url -OutFile $path
  $actual = (Get-FileHash $path -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($actual -ne $sha256.ToLowerInvariant()) {
    Remove-Item $path -Force
    throw "$(Split-Path $path -Leaf) SHA-256 mismatch: expected $sha256, got $actual."
  }
}

Get-Verified $lock["url"] $lock["sha256"] "target/release/libmpv-2.dll"
# Licence files of the libraries bundled in the DLL -> target/release/licenses/<package>/
$zip = "target/release/libmpv-licenses.zip"
Get-Verified $lock["licenses_url"] $lock["licenses_sha256"] $zip
if (Test-Path target/release/licenses) { Remove-Item target/release/licenses -Recurse -Force }
Expand-Archive -Path $zip -DestinationPath target/release
# fehrust's own copies of the LGPL/GPL texts sit next to them.
Copy-Item licenses/*.txt target/release/licenses/
if (-not (Test-Path target/release/licenses/LGPL-2.1.txt)) { throw "licenses/LGPL-2.1.txt missing" }

if ($RequireSource) {
  # The corresponding source must be published with the pinned DLL.
  $src = Invoke-WebRequest -Uri $lock["source_url"] -Method Head
  if ($src.StatusCode -ne 200) { throw "libmpv source archive not found at $($lock['source_url'])" }
}
