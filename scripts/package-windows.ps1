# Builds the Windows installer, portable executable, and SHA-256 checksums from target/release/AteXMusic.exe.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = (Select-String '^version = "([^"]+)"' "$root/Cargo.toml").Matches[0].Groups[1].Value
$out = New-Item -ItemType Directory -Force -Path "$root/dist/windows"
$portable = Join-Path $out "AteXMusic-$version-Portable.exe"
$setup = Join-Path $out "AteXMusic-$version-Setup.exe"
$exe = Join-Path $root "target/release/AteXMusic.exe"
if (-not (Test-Path -LiteralPath $exe)) {
    throw "Release binary not found at $exe. Run: cargo build --locked --release -p mystify"
}
Copy-Item -LiteralPath $exe -Destination $portable -Force
Copy-Item -LiteralPath $portable -Destination $setup -Force
# The app launches in installer mode when the binary ends with this 16-byte marker.
# See crates/mystify/src/setup/install.rs.
[IO.File]::AppendAllText($setup, 'AteXMusic.Set.v1', [Text.Encoding]::ASCII)
$sums = Get-Item -LiteralPath $setup, $portable | ForEach-Object {
    "$((Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLower())  $($_.Name)"
}
[IO.File]::WriteAllText((Join-Path $out 'SHA256SUMS.txt'), ($sums -join "`n") + "`n", [Text.Encoding]::ASCII)
Get-ChildItem -LiteralPath $out
