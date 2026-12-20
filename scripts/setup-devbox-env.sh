#!/usr/bin/env bash
set -euo pipefail

# Idempotent, non-interactive environment setup for Akai (Horizon 26.3)
# Configures Rust 1.99.1, Horizon Mod SDK (.horizon/sdk/api), Horizon Linux x86_64
# binaries, prebuilt server SDK, Lavapipe software Vulkan, and Minecraft 26.3 resources.

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SDK_REPO="${SDK_REPO:-Sayayai/horizonarm}"
SDK_TAG="${SDK_TAG:-sdk-c666da0c}"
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

# 1. Ensure ~/.bashrc works in non-interactive shells and exports Horizon paths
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

# 2. Pinned Rust toolchain (must match Horizon SDK prebuilt ABI)
if ! rustup toolchain list | grep -q "^${RUST_PIN}"; then
  echo "[setup] Installing Rust ${RUST_PIN} toolchain..."
  rustup toolchain install "${RUST_PIN}" --profile minimal
fi

# 3. Lavapipe software Vulkan + Xvfb for Stage 3 --offscreen UI tests
if [[ ! -f /usr/share/vulkan/icd.d/lvp_icd.json ]] || ! command -v xvfb-run >/dev/null 2>&1; then
  echo "[setup] Installing mesa-vulkan-drivers and xvfb..."
  sudo apt-get update -qq
  sudo apt-get install -y -qq --no-install-recommends mesa-vulkan-drivers xvfb
fi

download_asset() {
  local asset="$1"
  local dest="$2"
  if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
    gh release download "${SDK_TAG}" -R "${SDK_REPO}" --pattern "${asset}" --dir "$(dirname "${dest}")" --clobber
  else
    curl -fsSL "https://github.com/${SDK_REPO}/releases/download/${SDK_TAG}/${asset}" -o "${dest}"
  fi
}

# 4. Horizon Mod SDK source into .horizon/sdk/api (for cargo test)
if [[ ! -f "${REPO_ROOT}/.horizon/sdk/api/crates/horizon-mod-api/Cargo.toml" ]]; then
  echo "[setup] Downloading Horizon Mod SDK (${SDK_TAG}) into .horizon/sdk/api..."
  mkdir -p "${REPO_ROOT}/.horizon/sdk/api" /tmp/horizon-sdk-dl
  download_asset "sdk.json" "/tmp/horizon-sdk-dl/sdk.json"
  download_asset "api-source.tar.xz" "/tmp/horizon-sdk-dl/api-source.tar.xz"
  cp /tmp/horizon-sdk-dl/sdk.json "${REPO_ROOT}/.horizon/sdk/sdk.json"
  tar -xJf /tmp/horizon-sdk-dl/api-source.tar.xz -C "${REPO_ROOT}/.horizon/sdk/api"
  rm -rf /tmp/horizon-sdk-dl
fi

# 5. Horizon Linux x86_64 binaries (horizon-server, horizon-client, horizon-ctl, horizon-prepare)
if [[ ! -x "${HORIZON_BIN_DIR}/horizon-server" ]]; then
  echo "[setup] Downloading Horizon Linux x86_64 binaries (${SDK_TAG})..."
  mkdir -p "${HORIZON_BIN_ROOT}"
  download_asset "horizon-linux-x86_64.tar.gz" "${HORIZON_BIN_ROOT}/horizon-linux-x86_64.tar.gz"
  tar -xzf "${HORIZON_BIN_ROOT}/horizon-linux-x86_64.tar.gz" -C "${HORIZON_BIN_ROOT}"
  rm -f "${HORIZON_BIN_ROOT}/horizon-linux-x86_64.tar.gz"
fi

# 6. Prebuilt server SDK (runtime + api slices for compiling native libakai.so)
if [[ ! -f "${HORIZON_SERVER_SDK}/horizon-prebuilt.json" ]] || [[ ! -f "${HORIZON_SERVER_SDK}/native_mod_entry.rs.template" ]]; then
  echo "[setup] Downloading Horizon prebuilt server SDK (${SDK_TAG})..."
  mkdir -p "${HORIZON_SERVER_SDK}"
  download_asset "runtime-x86_64-unknown-linux-gnu-server.tar.xz" "${HORIZON_SERVER_SDK}/runtime-x86_64-unknown-linux-gnu-server.tar.xz"
  download_asset "api-x86_64-unknown-linux-gnu-server.tar.xz" "${HORIZON_SERVER_SDK}/api-x86_64-unknown-linux-gnu-server.tar.xz"
  tar -xJf "${HORIZON_SERVER_SDK}/runtime-x86_64-unknown-linux-gnu-server.tar.xz" -C "${HORIZON_SERVER_SDK}"
  tar -xJf "${HORIZON_SERVER_SDK}/api-x86_64-unknown-linux-gnu-server.tar.xz" -C "${HORIZON_SERVER_SDK}"
  rm -f "${HORIZON_SERVER_SDK}"/*.tar.xz
fi

# 7. Link or prepare Minecraft 26.3 resources only if the user already has local game files
# (Horizon requires resources prepared from your own copy of Minecraft Java Edition;
# this script does not download Mojang game jars.)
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
