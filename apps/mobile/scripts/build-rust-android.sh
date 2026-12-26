#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MOBILE_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
REPO_ROOT="$(cd "${MOBILE_DIR}/../.." && pwd)"

SDK_ROOT="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-${HOME}/Android/Sdk}}"
NDK_ROOT="${ANDROID_NDK_HOME:-${NDK_HOME:-}}"
if [[ -z "${NDK_ROOT}" ]]; then
  NDK_ROOT="$(ls -1d "${SDK_ROOT}/ndk/"* 2>/dev/null | sort -V | tail -n 1 || true)"
fi
if [[ -z "${NDK_ROOT}" || ! -d "${NDK_ROOT}" ]]; then
  echo "Android NDK not found. Set ANDROID_NDK_HOME or NDK_HOME." >&2
  exit 1
fi

HOST_OS="$(uname -s | tr '[:upper:]' '[:lower:]')"
case "${HOST_OS}" in
  linux*) HOST_TAG="linux-x86_64" ;;
  darwin*) HOST_TAG="darwin-x86_64" ;;
  *) echo "Unsupported host OS: ${HOST_OS}" >&2; exit 1 ;;
esac

TOOLCHAIN_ROOT="${NDK_ROOT}/toolchains/llvm/prebuilt/${HOST_TAG}"
TOOLCHAIN_BIN="${TOOLCHAIN_ROOT}/bin"
SYSROOT="${TOOLCHAIN_ROOT}/sysroot"
CLANG_INCLUDE="$(ls -1d "${TOOLCHAIN_ROOT}/lib/clang/"*/include | sort -V | tail -n 1)"
PROFILE="${TUNIFY_RUST_PROFILE:-release}"
ABIS="${TUNIFY_ANDROID_ABIS:-arm64-v8a,armeabi-v7a,x86_64}"
JNI_LIBS_DIR="${MOBILE_DIR}/android/app/src/main/jniLibs"

build_abi() {
  local abi="$1"
  local rust_target sysroot_triple clang_prefix env_key cc_key
  case "${abi}" in
    arm64-v8a)
      rust_target="aarch64-linux-android"
      sysroot_triple="aarch64-linux-android"
      clang_prefix="aarch64-linux-android26"
      env_key="AARCH64_LINUX_ANDROID"
      cc_key="aarch64_linux_android"
      ;;
    armeabi-v7a)
      rust_target="armv7-linux-androideabi"
      sysroot_triple="arm-linux-androideabi"
      clang_prefix="armv7a-linux-androideabi26"
      env_key="ARMV7_LINUX_ANDROIDEABI"
      cc_key="armv7_linux_androideabi"
      ;;
    x86_64)
      rust_target="x86_64-linux-android"
      sysroot_triple="x86_64-linux-android"
      clang_prefix="x86_64-linux-android26"
      env_key="X86_64_LINUX_ANDROID"
      cc_key="x86_64_linux_android"
      ;;
    *)
      echo "Unsupported Android ABI: ${abi}" >&2
      exit 1
      ;;
  esac

  local cc="${TOOLCHAIN_BIN}/${clang_prefix}-clang"
  local cxx="${TOOLCHAIN_BIN}/${clang_prefix}-clang++"
  local ar="${TOOLCHAIN_BIN}/llvm-ar"
  local ranlib="${TOOLCHAIN_BIN}/llvm-ranlib"

  export "CC_${cc_key}=${cc}"
  export "CXX_${cc_key}=${cxx}"
  export "AR_${cc_key}=${ar}"
  export "RANLIB_${cc_key}=${ranlib}"
  export "CARGO_TARGET_${env_key}_LINKER=${cc}"
  export "CARGO_TARGET_${env_key}_AR=${ar}"
  export "BINDGEN_EXTRA_CLANG_ARGS_${cc_key}=--sysroot=${SYSROOT} -isystem ${CLANG_INCLUDE} -isystem ${SYSROOT}/usr/include -isystem ${SYSROOT}/usr/include/${sysroot_triple} -D__ANDROID_API__=26"

  local flags=()
  if [[ "${PROFILE}" == "release" ]]; then
    flags+=(--release)
  fi

  echo "Building tunify-android (${PROFILE}) for ${abi} (${rust_target})..."
  (cd "${REPO_ROOT}" && cargo build -p tunify-android --target "${rust_target}" "${flags[@]}")

  mkdir -p "${JNI_LIBS_DIR}/${abi}"
  cp "${REPO_ROOT}/target/${rust_target}/${PROFILE}/libtunify_android.so" "${JNI_LIBS_DIR}/${abi}/libtunify_android.so"
}

IFS=',' read -ra ABI_LIST <<< "${ABIS}"
for abi in "${ABI_LIST[@]}"; do
  abi_trimmed="$(echo "${abi}" | xargs)"
  [[ -n "${abi_trimmed}" ]] && build_abi "${abi_trimmed}"
done
