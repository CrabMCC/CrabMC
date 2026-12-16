#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?Usage: package-tarball.sh <version> [binary_path] [output_dir]}"
BINARY_PATH="${2:-target/release/crabmc}"
OUTPUT_DIR="${3:-dist}"

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/../.." && pwd)"

if [[ "${BINARY_PATH}" != /* ]]; then
    BINARY_PATH="${REPO_ROOT}/${BINARY_PATH}"
fi
if [[ "${OUTPUT_DIR}" != /* ]]; then
    OUTPUT_DIR="${REPO_ROOT}/${OUTPUT_DIR}"
fi

if [[ ! -f "${BINARY_PATH}" ]]; then
    echo "Error: release binary not found at ${BINARY_PATH}" >&2
    exit 1
fi

mkdir -p "${OUTPUT_DIR}"
STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/crab-tarball.XXXXXX")"
trap 'rm -rf "${STAGE_DIR}"' EXIT

PKG_NAME="Crab-${VERSION}-linux-x64"
PKG_DIR="${STAGE_DIR}/${PKG_NAME}"
mkdir -p \
    "${PKG_DIR}/share/applications" \
    "${PKG_DIR}/share/icons/hicolor/256x256/apps" \
    "${PKG_DIR}/share/icons/hicolor/scalable/apps" \
    "${PKG_DIR}/share/metainfo"

install -m 0755 "${BINARY_PATH}" "${PKG_DIR}/crabrun"

# Empacota o runtime Qt 6 (bibliotecas, plugins XCB/Wayland, qt.conf e RPATHs)
# de forma autocontida no tarball.
bash "${SCRIPT_DIR}/bundle-qt.sh" \
    "${PKG_DIR}/crabrun" \
    "${PKG_DIR}/lib" \
    "${PKG_DIR}/lib/qt6/plugins" \
    "${PKG_DIR}" \
    "lib/qt6/plugins" \
    '$ORIGIN/lib' \
    '$ORIGIN/../../..'

LEGACY_FIX_JAR="${REPO_ROOT}/app/resources/legacy-fix/crab-legacy-fix.jar"
if [[ -f "${LEGACY_FIX_JAR}" ]]; then
    install -m 0644 "${LEGACY_FIX_JAR}" "${PKG_DIR}/crab-legacy-fix.jar"
fi

LOCAL_SKINS_JAR="${REPO_ROOT}/app/resources/local-skins/crab-local-skins.jar"
if [[ -f "${LOCAL_SKINS_JAR}" ]]; then
    install -m 0644 "${LOCAL_SKINS_JAR}" "${PKG_DIR}/crab-local-skins.jar"
fi
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.desktop" "${PKG_DIR}/share/applications/org.crablauncher.Crab.desktop"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.png" "${PKG_DIR}/share/icons/hicolor/256x256/apps/org.crablauncher.Crab.png"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.png" "${PKG_DIR}/share/icons/hicolor/256x256/apps/crabrun.png"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.png" "${PKG_DIR}/share/icons/hicolor/256x256/apps/crabmc.png"
install -m 0644 "${REPO_ROOT}/app/resources/branding/app-icons/logo-icon.svg" "${PKG_DIR}/share/icons/hicolor/scalable/apps/org.crablauncher.Crab.svg"
install -m 0644 "${REPO_ROOT}/app/resources/branding/app-icons/logo-icon.svg" "${PKG_DIR}/share/icons/hicolor/scalable/apps/crabrun.svg"
install -m 0644 "${REPO_ROOT}/app/resources/branding/app-icons/logo-icon.svg" "${PKG_DIR}/share/icons/hicolor/scalable/apps/crabmc.svg"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.metainfo.xml" "${PKG_DIR}/share/metainfo/org.crablauncher.Crab.metainfo.xml"
install -m 0644 "${SCRIPT_DIR}/README-LINUX.txt" "${PKG_DIR}/README-LINUX.txt"

for doc in LICENSE TERMS.md PRIVACY.md THIRD_PARTY_NOTICES.md; do
    install -m 0644 "${REPO_ROOT}/${doc}" "${PKG_DIR}/${doc}"
done

cat > "${PKG_DIR}/install-desktop.sh" <<'EOF'
#!/usr/bin/env sh
set -eu
HERE="$(cd -- "$(dirname -- "$0")" && pwd)"
DATA_HOME="${XDG_DATA_HOME:-${HOME}/.local/share}"

mkdir -p \
    "${DATA_HOME}/applications" \
    "${DATA_HOME}/icons/hicolor/256x256/apps" \
    "${DATA_HOME}/icons/hicolor/scalable/apps" \
    "${DATA_HOME}/metainfo"

cp "${HERE}/share/icons/hicolor/256x256/apps/org.crablauncher.Crab.png" \
   "${DATA_HOME}/icons/hicolor/256x256/apps/org.crablauncher.Crab.png"
cp "${HERE}/share/icons/hicolor/256x256/apps/crabrun.png" \
   "${DATA_HOME}/icons/hicolor/256x256/apps/crabrun.png"
cp "${HERE}/share/icons/hicolor/256x256/apps/crabmc.png" \
   "${DATA_HOME}/icons/hicolor/256x256/apps/crabmc.png"
cp "${HERE}/share/icons/hicolor/scalable/apps/org.crablauncher.Crab.svg" \
   "${DATA_HOME}/icons/hicolor/scalable/apps/org.crablauncher.Crab.svg"
cp "${HERE}/share/icons/hicolor/scalable/apps/crabrun.svg" \
   "${DATA_HOME}/icons/hicolor/scalable/apps/crabrun.svg"
cp "${HERE}/share/icons/hicolor/scalable/apps/crabmc.svg" \
   "${DATA_HOME}/icons/hicolor/scalable/apps/crabmc.svg"
cp "${HERE}/share/metainfo/org.crablauncher.Crab.metainfo.xml" \
   "${DATA_HOME}/metainfo/org.crablauncher.Crab.metainfo.xml"

sed "s|^Exec=crabrun$|TryExec=${HERE}/crabrun\nExec=\"${HERE}/crabrun\"|" \
    "${HERE}/share/applications/org.crablauncher.Crab.desktop" \
    > "${DATA_HOME}/applications/org.crablauncher.Crab.desktop"

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -f -t "${DATA_HOME}/icons/hicolor" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${DATA_HOME}/applications" >/dev/null 2>&1 || true
fi

echo "Installed CrabMC desktop entry and icons under ${DATA_HOME}."
EOF
chmod 0755 "${PKG_DIR}/install-desktop.sh"

OUT_FILE="${OUTPUT_DIR}/${PKG_NAME}.tar.gz"
rm -f "${OUT_FILE}"
tar -C "${STAGE_DIR}" -czf "${OUT_FILE}" "${PKG_NAME}"

echo "Successfully built tarball: ${OUT_FILE}"
