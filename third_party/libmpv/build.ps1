# Build LGPL libmpv-2.dll in Docker. Output: third_party/libmpv/out/, or
# out-arm64/ with -Arch arm64 (which compiles Clang first and takes hours longer).
param([ValidateSet("x86_64", "arm64")][string]$Arch = "x86_64")
$ErrorActionPreference = "Stop"
$here = $PSScriptRoot
$suffix = if ($Arch -eq "x86_64") { "" } else { "-$Arch" }
$out = "$here/out$suffix"
$volume = "fehrust-libmpv-work$suffix"
docker build -t fehrust-libmpv-build $here
if ($LASTEXITCODE -ne 0) { throw "docker build failed" }
New-Item -ItemType Directory -Force $out | Out-Null
docker run --rm --cpuset-cpus 0-1 -v "${volume}:/work" -v "${out}:/out" `
  -v "${here}/build.sh:/build.sh:ro" fehrust-libmpv-build bash /build.sh $Arch
if ($LASTEXITCODE -ne 0) { throw "libmpv build failed" }
docker run --rm -v "${volume}:/work" -v "${out}:/out" `
  -v "${here}/collect-evidence.sh:/collect-evidence.sh:ro" fehrust-libmpv-build bash /collect-evidence.sh $Arch
if ($LASTEXITCODE -ne 0) { throw "collecting libmpv evidence failed" }
