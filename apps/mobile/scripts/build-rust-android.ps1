$ErrorActionPreference = "Stop"

$MobileDir = Split-Path -Parent $PSScriptRoot
$RepoRoot = Resolve-Path (Join-Path $MobileDir "..\..")

$SdkRoot = if ($env:ANDROID_HOME) { $env:ANDROID_HOME }
    elseif ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT }
    else { Join-Path $env:LOCALAPPDATA "Android\Sdk" }

$LocalProps = Join-Path $MobileDir "android\local.properties"
if (-not (Test-Path $LocalProps) -and (Test-Path $SdkRoot)) {
    $escapedSdk = ($SdkRoot -replace '\\', '\\\\') -replace ':', '\:'
    Set-Content -Path $LocalProps -Value "sdk.dir=$escapedSdk" -Encoding ASCII
}

$NdkRoot = if ($env:ANDROID_NDK_HOME) { $env:ANDROID_NDK_HOME }
    elseif ($env:NDK_HOME) { $env:NDK_HOME }
    else {
        $NdkBase = Join-Path $SdkRoot "ndk"
        if (-not (Test-Path $NdkBase)) {
            throw "Android NDK not found under $NdkBase. Set ANDROID_NDK_HOME or install NDK via Android Studio."
        }
        Get-ChildItem $NdkBase -Directory | Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName
    }

$ToolchainRoot = Join-Path $NdkRoot "toolchains\llvm\prebuilt\windows-x86_64"
$ToolchainBin = Join-Path $ToolchainRoot "bin"
if (-not (Test-Path $ToolchainBin)) {
    throw "Android NDK LLVM toolchain not found at $ToolchainBin"
}

$Sysroot = (Join-Path $ToolchainRoot "sysroot") -replace '\\', '/'
$ClangIncludeDir = (Get-ChildItem (Join-Path $ToolchainRoot "lib\clang") -Directory | Sort-Object Name -Descending | Select-Object -First 1 -ExpandProperty FullName)
$ClangInclude = (Join-Path $ClangIncludeDir "include") -replace '\\', '/'

$Profile = if ($env:TUNIFY_RUST_PROFILE -eq "release") { "release" } else { "debug" }
$TargetDir = Join-Path $RepoRoot "target"
$JniLibsDir = Join-Path $MobileDir "android\app\src\main\jniLibs"

$Abis = if ($env:TUNIFY_ANDROID_ABIS) {
    $env:TUNIFY_ANDROID_ABIS.Split(",") | ForEach-Object { $_.Trim() } | Where-Object { $_ }
} else {
    @("arm64-v8a", "armeabi-v7a", "x86_64")
}

$AbiMap = @{
    "arm64-v8a" = @{
        RustTarget = "aarch64-linux-android"
        SysrootTriple = "aarch64-linux-android"
        ClangPrefix = "aarch64-linux-android24"
        EnvKey = "AARCH64_LINUX_ANDROID"
        CcKey = "aarch64_linux_android"
    }
    "armeabi-v7a" = @{
        RustTarget = "armv7-linux-androideabi"
        SysrootTriple = "arm-linux-androideabi"
        ClangPrefix = "armv7a-linux-androideabi24"
        EnvKey = "ARMV7_LINUX_ANDROIDEABI"
        CcKey = "armv7_linux_androideabi"
    }
    "x86_64" = @{
        RustTarget = "x86_64-linux-android"
        SysrootTriple = "x86_64-linux-android"
        ClangPrefix = "x86_64-linux-android24"
        EnvKey = "X86_64_LINUX_ANDROID"
        CcKey = "x86_64_linux_android"
    }
}

$ArExe = Join-Path $ToolchainBin "llvm-ar.exe"
$RanlibExe = Join-Path $ToolchainBin "llvm-ranlib.exe"

Push-Location $RepoRoot
try {
    foreach ($abi in $Abis) {
        if (-not $AbiMap.ContainsKey($abi)) {
            throw "Unsupported Android ABI: $abi"
        }
        $cfg = $AbiMap[$abi]
        $cc = Join-Path $ToolchainBin "$($cfg.ClangPrefix)-clang.cmd"
        $cxx = Join-Path $ToolchainBin "$($cfg.ClangPrefix)-clang++.cmd"
        if (-not (Test-Path $cc)) {
            throw "Missing NDK compiler $cc"
        }

        Set-Item -Path "Env:CC_$($cfg.CcKey)" -Value $cc
        Set-Item -Path "Env:CXX_$($cfg.CcKey)" -Value $cxx
        Set-Item -Path "Env:AR_$($cfg.CcKey)" -Value $ArExe
        Set-Item -Path "Env:RANLIB_$($cfg.CcKey)" -Value $RanlibExe
        Set-Item -Path "Env:CARGO_TARGET_$($cfg.EnvKey)_LINKER" -Value $cc
        Set-Item -Path "Env:CARGO_TARGET_$($cfg.EnvKey)_AR" -Value $ArExe
        Set-Item -Path "Env:BINDGEN_EXTRA_CLANG_ARGS_$($cfg.CcKey)" -Value "--sysroot=$Sysroot -isystem $ClangInclude -isystem $Sysroot/usr/include -isystem $Sysroot/usr/include/$($cfg.SysrootTriple) -D__ANDROID_API__=24"

        Write-Host "Building tunify-android ($Profile) for $abi ($($cfg.RustTarget))..."
        $cargoArgs = @("build", "-p", "tunify-android", "--target", $cfg.RustTarget)
        if ($Profile -eq "release") {
            $cargoArgs += "--release"
        }
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed for $($cfg.RustTarget)"
        }

        $soSrc = Join-Path $TargetDir "$($cfg.RustTarget)\$Profile\libtunify_android.so"
        if (-not (Test-Path $soSrc)) {
            throw "Expected native library not found at $soSrc"
        }
        $abiOut = Join-Path $JniLibsDir $abi
        New-Item -ItemType Directory -Force -Path $abiOut | Out-Null
        Copy-Item -Force $soSrc (Join-Path $abiOut "libtunify_android.so")
        Write-Host "Staged $abiOut\libtunify_android.so"
    }
}
finally {
    Pop-Location
}
