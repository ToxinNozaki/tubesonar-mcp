# TubeSonar installer for Windows. Downloads one file, checks it, and sets up your MCP clients.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$base = 'https://github.com/ToxinNozaki/tubesonar-mcp/releases/latest/download'
$file = 'tubesonar-windows-x64.exe'
$dir = Join-Path $HOME '.tubesonar\bin'
$exe = Join-Path $dir 'tubesonar.exe'
$new = "$exe.new"

New-Item -ItemType Directory -Force $dir | Out-Null
Write-Host 'Downloading TubeSonar...'
Invoke-WebRequest "$base/$file" -OutFile $new -UseBasicParsing
$sums = (Invoke-WebRequest "$base/SHA256SUMS" -UseBasicParsing).Content
if ($sums -is [byte[]]) { $sums = [Text.Encoding]::UTF8.GetString($sums) }
$want = ($sums -split "`n" | Where-Object { $_ -match "\s$([regex]::Escape($file))\s*$" }) -replace '\s.*', ''
$have = (Get-FileHash $new -Algorithm SHA256).Hash
if (-not $want -or $have -ne $want.Trim()) {
    Remove-Item $new
    throw 'The download did not match its checksum. Nothing was installed.'
}

# Windows will not overwrite a program that is running, but it can be renamed.
Remove-Item "$exe.old" -ErrorAction SilentlyContinue
if (Test-Path $exe) { Move-Item $exe "$exe.old" -Force }
Move-Item $new $exe

$path = [Environment]::GetEnvironmentVariable('Path', 'User')
if (($path -split ';') -notcontains $dir) {
    [Environment]::SetEnvironmentVariable('Path', (@($path, $dir) | Where-Object { $_ }) -join ';', 'User')
}
$env:Path += ";$dir"
& $exe setup
