package crab.legacyfix.compatibility;

import java.net.URL;
import java.net.URLDecoder;
import java.util.Locale;

/**
 * Matches discontinued Minecraft skin and cape HTTP endpoints from Alpha, Beta,
 * and Release 1.0 - 1.7.5 clients and extracts the requested player username.
 */
public final class LegacyUrlMatcher {
    public enum TextureKind {
        SKIN,
        CAPE
    }

    public static final class Match {
        private final TextureKind kind;
        private final String username;

        public Match(TextureKind kind, String username) {
            this.kind = kind;
            this.username = username;
        }

        public TextureKind getKind() {
            return kind;
        }

        public String getUsername() {
            return username;
        }
    }

    private LegacyUrlMatcher() {}

    public static Match match(URL url) {
        if (url == null) {
            return null;
        }
        String host = url.getHost();
        if (host == null) {
            return null;
        }
        String lowerHost = host.toLowerCase(Locale.ROOT);
        String path = url.getPath() != null ? url.getPath() : "";
        String query = url.getQuery();

        // 1. Alpha / early Beta:
        //    http://www.minecraft.net/skin/<username>.png
        //    http://www.minecraft.net/cloak/get.jsp?user=<username>
        if (lowerHost.equals("www.minecraft.net") || lowerHost.equals("minecraft.net")) {
            if (path.startsWith("/skin/") && path.endsWith(".png")) {
                String user = extractPngName(path, "/skin/");
                return validUser(user) ? new Match(TextureKind.SKIN, user) : null;
            }
            if (path.equals("/cloak/get.jsp") && query != null) {
                String user = extractQueryParam(query, "user");
                return validUser(user) ? new Match(TextureKind.CAPE, user) : null;
            }
            return null;
        }

        // 2. Late Beta & Releases 1.0 - 1.5.2 (Amazon S3) and 1.6.1 - 1.7.5 (skins.minecraft.net):
        //    http://s3.amazonaws.com/MinecraftSkins/<username>.png
        //    http://s3.amazonaws.com/MinecraftCloaks/<username>.png
        //    http://skins.minecraft.net/MinecraftSkins/<username>.png
        //    http://skins.minecraft.net/MinecraftCloaks/<username>.png
        if (lowerHost.equals("s3.amazonaws.com") || lowerHost.equals("skins.minecraft.net")) {
            if (path.startsWith("/MinecraftSkins/") && path.endsWith(".png")) {
                String user = extractPngName(path, "/MinecraftSkins/");
                return validUser(user) ? new Match(TextureKind.SKIN, user) : null;
            }
            if (path.startsWith("/MinecraftCloaks/") && path.endsWith(".png")) {
                String user = extractPngName(path, "/MinecraftCloaks/");
                return validUser(user) ? new Match(TextureKind.CAPE, user) : null;
            }
        }

        return null;
    }

    private static String extractPngName(String path, String prefix) {
        String raw = path.substring(prefix.length(), path.length() - 4);
        try {
            raw = URLDecoder.decode(raw, "UTF-8");
        } catch (Exception ignored) {
            // Keep raw value
        }
        return raw.trim();
    }

    private static String extractQueryParam(String query, String key) {
        String[] pairs = query.split("&");
        for (String pair : pairs) {
            int eq = pair.indexOf('=');
            if (eq > 0) {
                String k = pair.substring(0, eq);
                if (k.equals(key)) {
                    String val = pair.substring(eq + 1);
                    try {
                        return URLDecoder.decode(val, "UTF-8").trim();
                    } catch (Exception ignored) {
                        return val.trim();
                    }
                }
            }
        }
        return null;
    }

    private static boolean validUser(String username) {
        if (username == null) {
            return false;
        }
        int len = username.length();
        if (len < 1 || len > 16) {
            return false;
        }
        for (int i = 0; i < len; i++) {
            char c = username.charAt(i);
            boolean ok = (c >= 'a' && c <= 'z')
                    || (c >= 'A' && c <= 'Z')
                    || (c >= '0' && c <= '9')
                    || c == '_';
            if (!ok) {
                return false;
            }
        }
        return true;
    }
}
