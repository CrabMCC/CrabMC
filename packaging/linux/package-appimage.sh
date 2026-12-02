#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:?Usage: package-appimage.sh <version> [binary_path] [output_dir]}"
BINARY_PATH="${2:-target/release/crab-launcher}"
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
    "${APPDIR}/usr/share/doc/crab-launcher"

install -m 0755 "${BINARY_PATH}" "${APPDIR}/usr/bin/crab-launcher"

LEGACY_FIX_JAR="${REPO_ROOT}/assets/tweaks/legacy-fix/crab-legacy-fix.jar"
if [[ -f "${LEGACY_FIX_JAR}" ]]; then
    install -m 0644 "${LEGACY_FIX_JAR}" "${APPDIR}/usr/bin/crab-legacy-fix.jar"
fi

LOCAL_SKINS_JAR="${REPO_ROOT}/assets/tweaks/local-skins/crab-local-skins.jar"
if [[ -f "${LOCAL_SKINS_JAR}" ]]; then
    install -m 0644 "${LOCAL_SKINS_JAR}" "${APPDIR}/usr/bin/crab-local-skins.jar"
fi

# Empacota bibliotecas opcionais de entrada X11 como fallback no AppImage (usadas apenas
# quando ausentes no sistema hospedeiro, mantendo compatibilidade com distros minimalistas).
for lib_name in libxkbcommon-x11.so.0 libxkbcommon.so.0 libxcb-xkb.so.1; do
    lib_path="$(ldconfig -p | awk -v name="${lib_name}" '$1 == name && $2 ~ /x86-64/ { print $NF; exit }')"
    if [[ -n "${lib_path}" && -f "${lib_path}" ]]; then
        cp -L "${lib_path}" "${APPDIR}/usr/lib/${lib_name}"
    fi
done
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.desktop" "${APPDIR}/usr/share/applications/org.crablauncher.Crab.desktop"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.desktop" "${APPDIR}/org.crablauncher.Crab.desktop"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.png" "${APPDIR}/usr/share/icons/hicolor/256x256/apps/org.crablauncher.Crab.png"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.png" "${APPDIR}/org.crablauncher.Crab.png"
ln -sf "org.crablauncher.Crab.png" "${APPDIR}/.DirIcon"
install -m 0644 "${REPO_ROOT}/assets/branding/logo-icon.svg" "${APPDIR}/usr/share/icons/hicolor/scalable/apps/org.crablauncher.Crab.svg"
install -m 0644 "${SCRIPT_DIR}/org.crablauncher.Crab.metainfo.xml" "${APPDIR}/usr/share/metainfo/org.crablauncher.Crab.metainfo.xml"

for doc in LICENSE TERMS.md PRIVACY.md THIRD_PARTY_NOTICES.md; do
    install -m 0644 "${REPO_ROOT}/${doc}" "${APPDIR}/usr/share/doc/crab-launcher/${doc}"
done

cat > "${APPDIR}/AppRun" <<'EOF'
#!/usr/bin/env sh
set -eu
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="${HERE}/usr/bin:${PATH}"
export LD_LIBRARY_PATH="${LD_LIBRARY_PATH:+${LD_LIBRARY_PATH}:}${HERE}/usr/lib"
exec "${HERE}/usr/bin/crab-launcher" "$@"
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
