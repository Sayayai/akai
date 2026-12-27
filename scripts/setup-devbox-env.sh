#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SDK_SOURCE="${SDK_SOURCE:-official}"
if [[ "${SDK_SOURCE}" == "official" ]]; then
  SDK_REPO="${SDK_REPO:-horizon-rust/horizon}"
  SERVER_TAG="${SERVER_TAG:-nightly}"
  SDK_TAG="${SDK_TAG:-auto}"
else
  SDK_REPO="${SDK_REPO:-Sayayai/horizonarm}"
  SDK_TAG="${SDK_TAG:-sdk-fe2aeab5}"
  SERVER_TAG="${SERVER_TAG:-${SDK_TAG}}"
fi
RUST_PIN="${RUST_PIN:-1.99.1}"
HORIZON_BIN_ROOT="${HORIZON_BIN_ROOT:-/tmp/horizon-bin}"
HORIZON_BIN_DIR="${HORIZON_BIN_ROOT}/horizon-linux-x86_64"
HORIZON_SERVER_SDK="${HORIZON_SERVER_SDK:-/tmp/horizon-server-sdk}"
HORIZON_SRC_DIR="${HORIZON_SRC_DIR:-/tmp/horizon-src}"
JDK25_DIR="${JDK25_DIR:-/tmp/jdk25}"
MC263_DIR="${MC263_DIR:-/tmp/mc263}"
RESOURCES_DIR="${HORIZON_SRC_DIR}/.local/horizon-client/26.3"
PREPARE_MC_263="${PREPARE_MC_263:-1}"

export DEBIAN_FRONTEND=noninteractive

if [[ -f "${HOME}/.bashrc" ]]; then
  sed -i '/case \$- in/,/esac/d' "${HOME}/.bashrc" 2>/dev/null || true
fi
touch "${HOME}/.bashrc"
for line in \
  "export HORIZON_BIN_DIR=\"${HORIZON_BIN_DIR}\"" \
  "export HORIZON_SERVER_SDK=\"${HORIZON_SERVER_SDK}\"" \
  "export HORIZON_RESOURCES_DIR=\"${RESOURCES_DIR}\"" \
  'export VK_ICD_FILENAMES="/usr/share/vulkan/icd.d/lvp_icd.json"' \
  'export HORIZON_NO_AUDIO=1' \
  'export HORIZON_LAUNCHER_NO_SELF_UPDATE=1' \
  'export HORIZON_TELEMETRY_URL=off'; do
  grep -qxF "${line}" "${HOME}/.bashrc" || echo "${line}" >> "${HOME}/.bashrc"
done

download_release_asset() {
  local tag="$1"
  local asset="$2"
  local dest="$3"
  if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
    gh release download "${tag}" -R "${SDK_REPO}" --pattern "${asset}" --dir "$(dirname "${dest}")" --clobber
  else
    curl -fsSL "https://github.com/${SDK_REPO}/releases/download/${tag}/${asset}" -o "${dest}"
  fi
}

if [[ "${SDK_TAG}" == "auto" ]]; then
  mkdir -p /tmp/horizon-sdk-meta
  download_release_asset "${SERVER_TAG}" "sdk.json" "/tmp/horizon-sdk-meta/sdk.json"
  SDK_COMMIT="$(jq -r '.build.commit // empty' /tmp/horizon-sdk-meta/sdk.json)"
  if [[ -z "${SDK_COMMIT}" ]]; then
    echo "[setup] ERROR: failed to resolve .build.commit from ${SDK_REPO}@${SERVER_TAG}/sdk.json" >&2
    exit 1
  fi
  SDK_TAG="sdk-${SDK_COMMIT}"
  RUST_PIN="$(jq -r '.toolchain.rust // "'"${RUST_PIN}"'"' /tmp/horizon-sdk-meta/sdk.json)"
  rm -rf /tmp/horizon-sdk-meta
fi

if ! rustup toolchain list | grep -q "^${RUST_PIN}"; then
  echo "[setup] Installing Rust ${RUST_PIN} toolchain..."
  rustup toolchain install "${RUST_PIN}" --profile minimal
fi

if [[ ! -f /usr/share/vulkan/icd.d/lvp_icd.json ]] || ! command -v xvfb-run >/dev/null 2>&1; then
  echo "[setup] Installing mesa-vulkan-drivers and xvfb..."
  sudo apt-get update -qq
  sudo apt-get install -y -qq --no-install-recommends mesa-vulkan-drivers xvfb
fi

if [[ ! -f "${REPO_ROOT}/.horizon/sdk/api/crates/horizon-mod-api/Cargo.toml" ]]; then
  echo "[setup] Downloading Horizon Mod SDK (${SDK_REPO}@${SDK_TAG}) into .horizon/sdk/api..."
  mkdir -p "${REPO_ROOT}/.horizon/sdk/api" /tmp/horizon-sdk-dl
  download_release_asset "${SDK_TAG}" "sdk.json" "/tmp/horizon-sdk-dl/sdk.json"
  download_release_asset "${SDK_TAG}" "api-source.tar.xz" "/tmp/horizon-sdk-dl/api-source.tar.xz"
  cp /tmp/horizon-sdk-dl/sdk.json "${REPO_ROOT}/.horizon/sdk/sdk.json"
  tar -xJf /tmp/horizon-sdk-dl/api-source.tar.xz -C "${REPO_ROOT}/.horizon/sdk/api"
  rm -rf /tmp/horizon-sdk-dl
fi

if [[ ! -x "${HORIZON_BIN_DIR}/horizon-server" ]]; then
  echo "[setup] Downloading Horizon Linux x86_64 binaries (${SDK_REPO}@${SERVER_TAG})..."
  mkdir -p "${HORIZON_BIN_ROOT}"
  download_release_asset "${SERVER_TAG}" "horizon-linux-x86_64.tar.gz" "${HORIZON_BIN_ROOT}/horizon-linux-x86_64.tar.gz"
  tar -xzf "${HORIZON_BIN_ROOT}/horizon-linux-x86_64.tar.gz" -C "${HORIZON_BIN_ROOT}"
  rm -f "${HORIZON_BIN_ROOT}/horizon-linux-x86_64.tar.gz"
fi

if [[ ! -f "${HORIZON_SERVER_SDK}/horizon-prebuilt.json" ]] || [[ ! -f "${HORIZON_SERVER_SDK}/native_mod_entry.rs.template" ]]; then
  echo "[setup] Downloading Horizon prebuilt server SDK (${SDK_REPO}@${SDK_TAG})..."
  mkdir -p "${HORIZON_SERVER_SDK}"
  download_release_asset "${SDK_TAG}" "runtime-x86_64-unknown-linux-gnu-server.tar.xz" "${HORIZON_SERVER_SDK}/runtime-x86_64-unknown-linux-gnu-server.tar.xz"
  download_release_asset "${SDK_TAG}" "api-x86_64-unknown-linux-gnu-server.tar.xz" "${HORIZON_SERVER_SDK}/api-x86_64-unknown-linux-gnu-server.tar.xz"
  tar -xJf "${HORIZON_SERVER_SDK}/runtime-x86_64-unknown-linux-gnu-server.tar.xz" -C "${HORIZON_SERVER_SDK}"
  tar -xJf "${HORIZON_SERVER_SDK}/api-x86_64-unknown-linux-gnu-server.tar.xz" -C "${HORIZON_SERVER_SDK}"
  rm -f "${HORIZON_SERVER_SDK}"/*.tar.xz
fi

if [[ ! -d "${RESOURCES_DIR}" ]] && [[ -f "${MC263_DIR}/server.jar" ]] && [[ -f "${MC263_DIR}/versions/26.3/26.3.jar" ]] && [[ -x "${JDK25_DIR}/bin/java" ]] && [[ -f "${HORIZON_SRC_DIR}/research-lock.json" ]]; then
  echo "[setup] Preparing Minecraft 26.3 resources from local ${MC263_DIR}..."
  "${HORIZON_BIN_DIR}/horizon-prepare" \
    --prepare \
    --root "${HORIZON_SRC_DIR}" \
    --java-home "${JDK25_DIR}" \
    --server-jar "${MC263_DIR}/server.jar" \
    --version-json "${MC263_DIR}/versions/26.3/26.3.json" \
    --client-jar "${MC263_DIR}/versions/26.3/26.3.jar" \
    --libraries-dir "${MC263_DIR}/libraries"
fi

if [[ -d "${RESOURCES_DIR}" ]]; then
  mkdir -p "${HORIZON_BIN_DIR}/.local/horizon-client"
  ln -sfn "${RESOURCES_DIR}" "${HORIZON_BIN_DIR}/.local/horizon-client/26.3"
fi

echo "[setup] Akai cloud environment is ready."
