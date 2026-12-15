# Build LGPL libmpv-2.dll in Docker. Output: third_party/libmpv/out/
$ErrorActionPreference = "Stop"
$here = $PSScriptRoot
docker build -t fehrust-libmpv-build $here
if ($LASTEXITCODE -ne 0) { throw "docker build failed" }
New-Item -ItemType Directory -Force "$here/out" | Out-Null
docker run --rm -v fehrust-libmpv-work:/work -v "${here}/out:/out" `
  -v "${here}/build.sh:/build.sh:ro" fehrust-libmpv-build bash /build.sh
if ($LASTEXITCODE -ne 0) { throw "libmpv build failed" }
