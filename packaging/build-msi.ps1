# Builds the .msi. Needs Rust, NASM (x86-64), WiX 5, and JDK 25 LTS as JAVA_HOME (plus an x64 JDK 25 as X64_JAVA_HOME on ARM).
# QuickJS (quickjs-kt-jvm) has no Windows ARM64 native DLL, so ARM64 builds bundle an x64 JRE under WoW64/Prism emulation.
param([string]$Version = (Select-String -Path "$PSScriptRoot\..\app\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..").Path
Set-Location $root

# Asked of the CPU, since an x64 PowerShell on ARM reports AMD64
$arm = (Get-CimInstance Win32_Processor).Architecture -eq 12
$target = if ($arm) { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
$name = if ($arm) { 'windows-arm64' } else { 'windows-x64' }
$rawVersion = $Version.TrimStart('v')
# WiX MSI ProductVersion requires numeric Major.Minor.Build; app binary keeps full prerelease version via KUROYOMI_VERSION.
$msiVersion = $rawVersion -replace '[-+].*', ''
function Run($cmd) { & $cmd @args; if ($LASTEXITCODE) { throw "$cmd failed ($LASTEXITCODE)" } }

function Read-ReleaseProp([string]$jdkPath, [string]$key) {
    $rel = Join-Path $jdkPath 'release'
    if (-not (Test-Path $rel)) { return $null }
    $line = Get-Content $rel | Where-Object { $_ -like "$key=*" } | Select-Object -First 1
    if (-not $line) { return $null }
    return ($line.Substring($key.Length + 1)).Trim('"')
}

# Strip surrounding quotes (matching host/gradlew.bat) and check JDKs up front before the Rust release build.
$javaHome = if ($env:JAVA_HOME) { $env:JAVA_HOME.Trim('"') } else { '' }
$x64JavaHome = if ($env:X64_JAVA_HOME) { $env:X64_JAVA_HOME.Trim('"') } else { '' }
$runtime = if ($arm) { $x64JavaHome } else { $javaHome }

if (-not $javaHome -or -not (Test-Path "$javaHome\bin\jlink.exe")) {
    throw 'Set JAVA_HOME to a JDK 25 LTS installation'
}
if (-not $runtime -or -not (Test-Path "$runtime\jmods")) {
    throw $(if ($arm) { 'Set X64_JAVA_HOME to an x64 JDK 25 LTS (ARM64 bundles an x64 JRE for QuickJS)' } else { 'Set JAVA_HOME to an x64 JDK 25 LTS' })
}
$haveVer = Read-ReleaseProp $javaHome 'JAVA_VERSION'
$wantVer = Read-ReleaseProp $runtime 'JAVA_VERSION'
$runtimeArch = Read-ReleaseProp $runtime 'OS_ARCH'
if (-not $haveVer -or -not $wantVer) {
    throw "Missing release metadata in JAVA_HOME ($javaHome) or runtime JDK ($runtime)"
}
if ($wantVer -ne $haveVer) {
    throw "jlink ($haveVer) can't link jmods from ($wantVer)"
}
if ($haveVer -notmatch '^25(\.|$)') {
    throw "Expected JDK 25 LTS, got JAVA_VERSION=$haveVer (set JAVA_HOME to Microsoft OpenJDK 25 LTS)"
}
if (-not $runtimeArch -or $runtimeArch -notin @('x86_64', 'amd64')) {
    throw "Bundled runtime must be x64 for QuickJS, got OS_ARCH=$runtimeArch ($runtime)"
}

# Prune leftover .prev*.exe and legacy nano-reader binaries/WebView2 dirs when unlocked.
Get-ChildItem "app\target\$target\release" -Filter 'kuroyomi.prev*.exe' -ErrorAction SilentlyContinue |
    Remove-Item -Force -ErrorAction SilentlyContinue
Get-ChildItem "app\target\$target\release" -Filter 'nano-reader*.exe' -ErrorAction SilentlyContinue |
    Remove-Item -Force -ErrorAction SilentlyContinue
Get-ChildItem "app\target\$target\release" -Directory -Filter 'nano-reader*.exe.WebView2' -ErrorAction SilentlyContinue |
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue

$prevKuroVer = $env:KUROYOMI_VERSION
$prevNanoVer = $env:NANO_VERSION
try {
    $env:KUROYOMI_VERSION = "v$rawVersion"
    $env:NANO_VERSION = "v$rawVersion"
    Run cargo build --release --target $target --manifest-path app\Cargo.toml
} finally {
    $env:KUROYOMI_VERSION = $prevKuroVer
    $env:NANO_VERSION = $prevNanoVer
}

Push-Location host
# Leftover daemons would hold a redirected build log open
$prevJH = $env:JAVA_HOME
try {
    $env:JAVA_HOME = $javaHome
    Run .\gradlew.bat test installDist --no-daemon '-Pkotlin.compiler.execution.strategy=in-process'
} finally {
    $env:JAVA_HOME = $prevJH
}
Pop-Location

Remove-Item -Recurse -Force dist -ErrorAction SilentlyContinue
$stage = "$root\dist\kuroyomi"
New-Item -ItemType Directory $stage | Out-Null
Copy-Item "app\target\$target\release\kuroyomi.exe" $stage
if (Test-Path "app\target\$target\release\WebView2Loader.dll") {
    Copy-Item "app\target\$target\release\WebView2Loader.dll" $stage
}
Copy-Item "$root\LICENSE","$root\OFL.txt","$root\THIRD_PARTY_NOTICES" $stage
Copy-Item -Recurse host\build\install\yomi-host "$stage\host"
Run "$javaHome\bin\jlink.exe" --module-path "$runtime\jmods" `
    --add-modules 'java.base,java.desktop,java.instrument,java.logging,java.xml,jdk.unsupported,jdk.crypto.ec,jdk.charsets,java.sql,jdk.localedata' `
    '--include-locales=en,ja,ko,zh,es,pt,fr,de,it,ru,id,vi,th,tr,ar,pl,uk' `
    --strip-debug --no-man-pages --no-header-files --compress=zip-6 --output "$stage\host\jre"
if (-not (Test-Path "$stage\host\jre\bin\java.exe")) {
    throw 'jlink finished without producing host\jre\bin\java.exe'
}

Run wix build packaging\kuro.wxs -arch $(if ($arm) { 'arm64' } else { 'x64' }) `
    -d Version=$msiVersion -d Source=$stage -d Icon="$root\packaging\kuro.ico" -o "$root\kuroyomi-$name.msi"
Write-Host "Built $root\kuroyomi-$name.msi (app v$rawVersion, MSI ProductVersion $msiVersion)"
