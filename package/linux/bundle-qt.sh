#!/usr/bin/env bash
set -euo pipefail

# Bundles Qt 6 shared libraries, platform plugins (XCB + Wayland), and qt.conf
# into a Linux package (AppImage or tarball) using RPATH so crabmc loads its own
# Qt 6 runtime without leaking LD_LIBRARY_PATH into child Minecraft processes.

BINARY_PATH="${1:?Usage: bundle-qt.sh <binary_path> <lib_dir> <plugins_dir> <qt_conf_dir> <plugins_rel_from_bin> <lib_rpath_from_bin> <lib_rpath_from_plugin>}"
LIB_DIR="${2:?}"
PLUGINS_DIR="${3:?}"
QT_CONF_DIR="${4:?}"
PLUGINS_REL_FROM_BIN="${5:?}"
LIB_RPATH_FROM_BIN="${6:?}"
LIB_RPATH_FROM_PLUGIN="${7:?}"

REQUIRE_QT="${CRAB_REQUIRE_QT:-0}"

if ! ldd "${BINARY_PATH}" | grep -q 'libQt6Core\.so\.6'; then
    if [[ "${REQUIRE_QT}" == "1" || "${REQUIRE_QT}" == "true" ]]; then
        echo "Error: CRAB_REQUIRE_QT is enabled, but ${BINARY_PATH} does not link libQt6Core.so.6" >&2
        exit 1
    fi
    echo "Binary does not link Qt 6; skipping Linux Qt bundling."
    exit 0
fi

QMAKE_BIN="${QMAKE:-$(command -v qmake6 || command -v qmake || true)}"
if [[ -z "${QMAKE_BIN}" || ! -x "${QMAKE_BIN}" ]]; then
    echo "Error: ${BINARY_PATH} links Qt 6, but qmake6/QMAKE was not found." >&2
    exit 1
fi

QT_LIBS_DIR="$("${QMAKE_BIN}" -query QT_INSTALL_LIBS)"
QT_PLUGINS_DIR="$("${QMAKE_BIN}" -query QT_INSTALL_PLUGINS)"

if [[ ! -d "${QT_LIBS_DIR}" || ! -d "${QT_PLUGINS_DIR}" ]]; then
    echo "Error: invalid Qt install directories (libs=${QT_LIBS_DIR}, plugins=${QT_PLUGINS_DIR})" >&2
    exit 1
fi

if ! command -v patchelf >/dev/null 2>&1; then
    echo "Error: patchelf is required to bundle Qt 6 libraries on Linux." >&2
    exit 1
fi

mkdir -p "${LIB_DIR}" "${PLUGINS_DIR}" "${QT_CONF_DIR}"

echo "Bundling Qt 6 runtime from ${QT_LIBS_DIR} and ${QT_PLUGINS_DIR}..."

# 1. Copy required Qt 6 plugins (XCB + Wayland + image formats + input contexts)
copy_plugin_dir() {
    local sub="$1"
    shift
    local src_dir="${QT_PLUGINS_DIR}/${sub}"
    [[ -d "${src_dir}" ]] || return 0
    mkdir -p "${PLUGINS_DIR}/${sub}"
    if [[ "$#" -eq 0 ]]; then
        for f in "${src_dir}"/*.so; do
            [[ -f "${f}" ]] && cp -L "${f}" "${PLUGINS_DIR}/${sub}/"
        done
    else
        for name in "$@"; do
            if [[ -f "${src_dir}/${name}" ]]; then
                cp -L "${src_dir}/${name}" "${PLUGINS_DIR}/${sub}/"
            fi
        done
    fi
}

copy_plugin_dir "platforms" \
    "libqxcb.so" \
    "libqwayland-generic.so" \
    "libqwayland-egl.so" \
    "libqoffscreen.so"
copy_plugin_dir "wayland-decoration-client"
copy_plugin_dir "wayland-graphics-integration-client"
copy_plugin_dir "wayland-shell-integration"
copy_plugin_dir "xcbglintegrations"
copy_plugin_dir "platforminputcontexts"
copy_plugin_dir "imageformats" \
    "libqsvg.so" \
    "libqico.so" \
    "libqjpeg.so" \
    "libqgif.so"
copy_plugin_dir "iconengines" "libqsvgicon.so"
copy_plugin_dir "styles"

if [[ ! -f "${PLUGINS_DIR}/platforms/libqxcb.so" ]]; then
    echo "Error: Qt 6 XCB platform plugin missing from ${PLUGINS_DIR}/platforms/libqxcb.so" >&2
    exit 1
fi

# 2. Decide which shared libraries should be bundled alongside Qt 6.
# Never bundle core glibc, libstdc++/libgcc_s, OpenGL/EGL/Mesa/DRM, X11/Wayland
# client libs, D-Bus, fontconfig/freetype, or GLib so host drivers stay compatible.
should_bundle_lib() {
    local soname="$1"
    local resolved="$2"

    # Always bundle everything from the Qt installation lib directory (Qt6 + Qt-bundled ICU).
    if [[ "${resolved}" == "${QT_LIBS_DIR}"/* ]]; then
        return 0
    fi

    case "${soname}" in
        libQt6*.so*|\
        libicu*.so*|\
        libdouble-conversion.so*|\
        libpcre2-16.so*|\
        libmd4c.so*|\
        libb2.so*|\
        libxcb-cursor.so*|\
        libxcb-icccm.so*|\
        libxcb-image.so*|\
        libxcb-keysyms.so*|\
        libxcb-randr.so*|\
        libxcb-render-util.so*|\
        libxcb-shape.so*|\
        libxcb-xinerama.so*|\
        libxcb-xkb.so*|\
        libxkbcommon-x11.so*|\
        libxkbcommon.so*)
            return 0
            ;;
        *)
            return 1
            ;;
    esac
}

# 3. Recursively discover and copy required shared libraries from binary + plugins.
declare -A SEEN_BINS=()
declare -A COPIED_LIBS=()
QUEUE=("${BINARY_PATH}")
while IFS= read -r -d '' plugin; do
    QUEUE+=("${plugin}")
done < <(find "${PLUGINS_DIR}" -type f -name '*.so' -print0)

idx=0
while (( idx < ${#QUEUE[@]} )); do
    target="${QUEUE[${idx}]}"
    idx=$((idx + 1))

    if [[ -n "${SEEN_BINS[${target}]+x}" ]]; then
        continue
    fi
    SEEN_BINS["${target}"]=1

    while IFS= read -r line; do
        # Parse "libFoo.so.1 => /path/to/libFoo.so.1 (0x...)"
        if [[ "${line}" =~ ^[[:space:]]*([^[:space:]]+)[[:space:]]*=\>[[:space:]]*([^[:space:]]+) ]]; then
            soname="${BASH_REMATCH[1]}"
            resolved="${BASH_REMATCH[2]}"
            if [[ "${resolved}" == "not" || ! -f "${resolved}" ]]; then
                continue
            fi
            if should_bundle_lib "${soname}" "${resolved}"; then
                if [[ -z "${COPIED_LIBS[${soname}]+x}" ]]; then
                    COPIED_LIBS["${soname}"]=1
                    dest="${LIB_DIR}/${soname}"
                    cp -L "${resolved}" "${dest}"
                    chmod 0755 "${dest}"
                    QUEUE+=("${dest}")
                fi
            fi
        fi
    done < <(LD_LIBRARY_PATH="${QT_LIBS_DIR}${LD_LIBRARY_PATH:+:${LD_LIBRARY_PATH}}" ldd "${target}" 2>/dev/null || true)
done

# 4. Patch RPATHs so crabmc, bundled libs, and bundled plugins resolve each other
#    relative to $ORIGIN without exporting LD_LIBRARY_PATH globally.
patchelf --set-rpath "${LIB_RPATH_FROM_BIN}" "${BINARY_PATH}"

while IFS= read -r -d '' libfile; do
    patchelf --set-rpath '$ORIGIN' "${libfile}"
done < <(find "${LIB_DIR}" -maxdepth 1 -type f -name '*.so*' -print0)

while IFS= read -r -d '' plugin; do
    patchelf --set-rpath "${LIB_RPATH_FROM_PLUGIN}" "${plugin}"
done < <(find "${PLUGINS_DIR}" -type f -name '*.so' -print0)

# 5. Write qt.conf next to crabmc so Qt always loads bundled plugins.
cat > "${QT_CONF_DIR}/qt.conf" <<EOF
[Paths]
Plugins = ${PLUGINS_REL_FROM_BIN}
EOF

# 6. Verify essential Qt 6 runtime libraries were bundled.
for req in libQt6Core.so.6 libQt6Gui.so.6 libQt6Widgets.so.6; do
    if [[ ! -f "${LIB_DIR}/${req}" ]]; then
        echo "Error: missing bundled Qt 6 library ${LIB_DIR}/${req}" >&2
        exit 1
    fi
done

echo "Verified bundled Qt 6 runtime (${#COPIED_LIBS[@]} libraries) and plugins in ${LIB_DIR}"
