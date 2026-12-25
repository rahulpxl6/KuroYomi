# Builds the .msi. Needs Rust, LLVM, WiX 5 and JDK 25 LTS as JAVA_HOME, plus an x64 JDK 25 as X64_JAVA_HOME on ARM.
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

# Check JDKs up front so missing X64_JAVA_HOME / mismatched jmods fail immediately before the Rust release build.
$runtime = if ($arm) { $env:X64_JAVA_HOME } else { $env:JAVA_HOME }
if (-not $env:JAVA_HOME -or -not (Test-Path "$env:JAVA_HOME\bin\jlink.exe")) {
    throw 'Set JAVA_HOME to a JDK 25 LTS installation'
}
if (-not $runtime -or -not (Test-Path "$runtime\jmods")) {
    throw $(if ($arm) { 'Set X64_JAVA_HOME to an x64 JDK 25 (ARM64 bundles an x64 JRE for QuickJS)' } else { 'Set JAVA_HOME to an x64 JDK 25' })
}
$wantVer = (Select-String -Path "$runtime\release" -Pattern '^JAVA_VERSION=' -ErrorAction SilentlyContinue | Select-Object -First 1).Line
$haveVer = (Select-String -Path "$env:JAVA_HOME\release" -Pattern '^JAVA_VERSION=' -ErrorAction SilentlyContinue | Select-Object -First 1).Line
if (-not $wantVer -or $wantVer -ne $haveVer) {
    throw "jlink ($haveVer) can't link jmods from ($wantVer)"
}

# Prune leftover .prev*.exe and legacy nano-reader binaries from earlier locked rebuilds when unlocked.
Get-ChildItem "app\target\$target\release" -Filter 'kuroyomi.prev*.exe' -ErrorAction SilentlyContinue |
    Remove-Item -Force -ErrorAction SilentlyContinue
Get-ChildItem "app\target\$target\release" -Filter 'nano-reader*.exe' -ErrorAction SilentlyContinue |
    Remove-Item -Force -ErrorAction SilentlyContinue

$env:KUROYOMI_VERSION = "v$rawVersion"
$env:NANO_VERSION = "v$rawVersion"
Run cargo build --release --target $target --manifest-path app\Cargo.toml
Push-Location host
# Leftover daemons would hold a redirected build log open
Run .\gradlew.bat test installDist --no-daemon '-Pkotlin.compiler.execution.strategy=in-process'
Pop-Location

Remove-Item -Recurse -Force dist -ErrorAction SilentlyContinue
$nano = "$root\dist\kuroyomi"
New-Item -ItemType Directory $nano | Out-Null
Copy-Item "app\target\$target\release\kuroyomi.exe" $nano
if (Test-Path "app\target\$target\release\WebView2Loader.dll") {
    Copy-Item "app\target\$target\release\WebView2Loader.dll" $nano
}
Copy-Item "$root\LICENSE","$root\OFL.txt","$root\THIRD_PARTY_NOTICES" $nano
Copy-Item -Recurse host\build\install\yomi-host "$nano\host"
Run "$env:JAVA_HOME\bin\jlink.exe" --module-path "$runtime\jmods" `
    --add-modules 'java.base,java.desktop,java.instrument,java.logging,java.xml,jdk.unsupported,jdk.crypto.ec,jdk.charsets,java.sql,jdk.localedata' `
    '--include-locales=en,ja,ko,zh,es,pt,fr,de,it,ru,id,vi,th,tr,ar,pl,uk' `
    --strip-debug --no-man-pages --no-header-files --compress=zip-6 --output "$nano\host\jre"

Run wix build packaging\kuro.wxs -arch $(if ($arm) { 'arm64' } else { 'x64' }) `
    -d Version=$msiVersion -d Source=$nano -d Icon="$root\packaging\kuro.ico" -o "$root\kuroyomi-$name.msi"
Write-Host "Built $root\kuroyomi-$name.msi (app $env:KUROYOMI_VERSION, MSI ProductVersion $msiVersion)"
