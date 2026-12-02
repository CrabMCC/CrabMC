package crab.localskins.compatibility;

import crab.localskins.textures.LocalTextureStore;

import java.net.URL;
import java.net.URLDecoder;
import java.util.Locale;
import java.util.regex.Pattern;

/**
 * Matches discontinued Alpha, Beta, and Release 1.0 - 1.7.5 HTTP skin and cape URLs
 * and serves the offline player's local textures directly from memory.
 */
public final class LegacyHttpAdapter {
    public enum ResponseKind {
        SKIN,
        CAPE
    }

    private static final Pattern ALPHA_PLACEHOLDER =
            Pattern.compile("^player\\d{0,4}$", Pattern.CASE_INSENSITIVE);

    private LegacyHttpAdapter() {}

    public static ResponseKind match(URL url, VersionEra era, LocalTextureStore store) {
        if (url == null || url.getHost() == null || store == null) {
            return null;
        }
        String host = url.getHost().toLowerCase(Locale.ROOT);
        String path = url.getPath() != null ? url.getPath() : "";
        String lowerPath = path.toLowerCase(Locale.ROOT);
        String query = url.getQuery();

        String requestedUser = null;
        ResponseKind kind = null;

        if (host.equals("www.minecraft.net") || host.equals("minecraft.net")) {
            if (lowerPath.startsWith("/skin/") && lowerPath.endsWith(".png")) {
                requestedUser = extractPngName(path, "/skin/");
                kind = ResponseKind.SKIN;
            } else if (lowerPath.equals("/cloak/get.jsp") && query != null) {
                requestedUser = extractQueryParam(query, "user");
                kind = ResponseKind.CAPE;
            }
        } else if (host.equals("s3.amazonaws.com") || host.equals("skins.minecraft.net")) {
            if (lowerPath.startsWith("/minecraftskins/") && lowerPath.endsWith(".png")) {
                requestedUser = extractPngName(path, "/MinecraftSkins/");
                kind = ResponseKind.SKIN;
            } else if (lowerPath.startsWith("/minecraftcloaks/") && lowerPath.endsWith(".png")) {
                requestedUser = extractPngName(path, "/MinecraftCloaks/");
                kind = ResponseKind.CAPE;
            }
        }

        if (kind == null || requestedUser == null || requestedUser.isEmpty()) {
            return null;
        }

        boolean matchesUser = requestedUser.equalsIgnoreCase(store.getUsername());
        boolean matchesAlphaPlaceholder = era != null
                && era.getKind() == VersionEra.Kind.ALPHA
                && ALPHA_PLACEHOLDER.matcher(requestedUser).matches();

        if (!matchesUser && !matchesAlphaPlaceholder) {
            return null;
        }

        if (kind == ResponseKind.SKIN && store.hasSkin()) {
            return ResponseKind.SKIN;
        }
        if (kind == ResponseKind.CAPE && store.hasCape()) {
            return ResponseKind.CAPE;
        }
        return null;
    }

    private static String extractPngName(String path, String prefix) {
        if (path.length() <= prefix.length() + 4) {
            return "";
        }
        String raw = path.substring(prefix.length(), path.length() - 4);
        try {
            raw = URLDecoder.decode(raw, "UTF-8");
        } catch (Exception ignored) {
        }
        return raw.trim();
    }

    private static String extractQueryParam(String query, String key) {
        String[] pairs = query.split("&");
        for (String pair : pairs) {
            int eq = pair.indexOf('=');
            if (eq > 0 && pair.substring(0, eq).equalsIgnoreCase(key)) {
                String val = pair.substring(eq + 1);
                try {
                    return URLDecoder.decode(val, "UTF-8").trim();
                } catch (Exception ignored) {
                    return val.trim();
                }
            }
        }
        return null;
    }
}
