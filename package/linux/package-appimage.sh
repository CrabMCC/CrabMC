#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?Usage: package-appimage.sh <version> [binary_path] [output_dir]}"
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
STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/crab-appdir.XXXXXX")"
trap 'rm -rf "${STAGE_DIR}"' EXIT

APPDIR="${STAGE_DIR}/Crab.AppDir"
mkdir -p \
    "${APPDIR}/usr/bin" \
    "${APPDIR}/usr/lib" \
    "${APPDIR}/usr/share/applications" \
    "${APPDIR}/usr/share/icons/hicolor/256x256/apps" \
    "${APPDIR}/usr/share/icons/hicolor/scalable/apps" \
    "${APPDIR}/usr/share/metainfo" \
    "${APPDIR}/usr/share/doc/crabmc"

install -m 0755 "${BINARY_PATH}" "${APPDIR}/usr/bin/crabrun"

LEGACY_FIX_JAR="${REPO_ROOT}/app/resources/legacy-fix/crab-legacy-fix.jar"
if [[ -f "${LEGACY_FIX_JAR}" ]]; then
    install -m 0644 "${LEGACY_FIX_JAR}" "${APPDIR}/usr/bin/crab-legacy-fix.jar"
fi

LOCAL_SKINS_JAR="${REPO_ROOT}/app/resources/local-skins/crab-local-skins.jar"
if [[ -f "${LOCAL_SKINS_JAR}" ]]; then
    install -m 0644 "${LOCAL_SKINS_JAR}" "${APPDIR}/usr/bin/crab-local-skins.jar"
fi

# Empacota o runtime Qt 6 (bibliotecas, plugins XCB/Wayland, qt.conf e RPATHs)
# de forma autocontida sem exportar LD_LIBRARY_PATH para processos filhos (Minecraft).
bash "${SCRIPT_DIR}/bundle-qt.sh" \
    "${APPDIR}/usr/bin/crabrun" \
    "${APPDIR}/usr/lib" \
    "${APPDIR}/usr/lib/qt6/plugins" \
    "${APPDIR}/usr/bin" \
    "../lib/qt6/plugins" \
    '$ORIGIN/../lib' \
    '$ORIGIN/../../..'
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.desktop" "${APPDIR}/usr/share/applications/org.crablauncher.Crab.desktop"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.desktop" "${APPDIR}/org.crablauncher.Crab.desktop"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.png" "${APPDIR}/usr/share/icons/hicolor/256x256/apps/org.crablauncher.Crab.png"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.png" "${APPDIR}/usr/share/icons/hicolor/256x256/apps/crabrun.png"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.png" "${APPDIR}/usr/share/icons/hicolor/256x256/apps/crabmc.png"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.png" "${APPDIR}/org.crablauncher.Crab.png"
ln -sf "org.crablauncher.Crab.png" "${APPDIR}/.DirIcon"
install -m 0644 "${REPO_ROOT}/app/resources/branding/app-icons/logo-icon.svg" "${APPDIR}/usr/share/icons/hicolor/scalable/apps/org.crablauncher.Crab.svg"
install -m 0644 "${REPO_ROOT}/app/resources/branding/app-icons/logo-icon.svg" "${APPDIR}/usr/share/icons/hicolor/scalable/apps/crabrun.svg"
install -m 0644 "${REPO_ROOT}/app/resources/branding/app-icons/logo-icon.svg" "${APPDIR}/usr/share/icons/hicolor/scalable/apps/crabmc.svg"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.metainfo.xml" "${APPDIR}/usr/share/metainfo/org.crablauncher.Crab.metainfo.xml"

for doc in LICENSE TERMS.md PRIVACY.md THIRD_PARTY_NOTICES.md; do
    install -m 0644 "${REPO_ROOT}/${doc}" "${APPDIR}/usr/share/doc/crabmc/${doc}"
done

cat > "${APPDIR}/AppRun" <<'EOF'
#!/usr/bin/env sh
set -eu
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="${HERE}/usr/bin:${PATH}"
exec "${HERE}/usr/bin/crabrun" "$@"
EOF
chmod 0755 "${APPDIR}/AppRun"

if command -v desktop-file-validate >/dev/null 2>&1; then
    desktop-file-validate "${APPDIR}/org.crablauncher.Crab.desktop"
fi

APPIMAGETOOL="${APPIMAGETOOL:-$(command -v appimagetool || true)}"
if [[ -z "${APPIMAGETOOL}" ]]; then
    echo "Error: appimagetool not found in PATH (set APPIMAGETOOL to its path)." >&2
    exit 1
fi

OUT_FILE="${OUTPUT_DIR}/Crab-${VERSION}-linux-x64.AppImage"
rm -f "${OUT_FILE}"

# --appimage-extract-and-run permite executar o appimagetool em ambientes sem FUSE (ex.: GitHub Actions).
export ARCH="x86_64"
export APPIMAGE_EXTRACT_AND_RUN=1
"${APPIMAGETOOL}" --no-appstream "${APPDIR}" "${OUT_FILE}"
chmod 0755 "${OUT_FILE}"

echo "Successfully built AppImage: ${OUT_FILE}"
