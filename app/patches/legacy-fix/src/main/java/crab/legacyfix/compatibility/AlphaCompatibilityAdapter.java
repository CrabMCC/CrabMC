package crab.legacyfix.compatibility;

import crab.legacyfix.compatibility.LegacyUrlMatcher.Match;
import crab.legacyfix.compatibility.LegacyUrlMatcher.TextureKind;

import java.net.URL;
import java.net.URLDecoder;
import java.util.Locale;
import java.util.regex.Pattern;

/**
 * Alpha-specific compatibility adapter.
 *
 * Minecraft Alpha clients (such as a1.2.6) launched via VanillaTweaker often ignore
 * the player name argument and fall back to a placeholder username like "Player524",
 * requesting `http://www.minecraft.net/skin/Player524.png`. This adapter remaps Alpha
 * placeholder usernames to the authenticated/configured launcher username and matches
 * all Alpha skin and cloak URL variants.
 */
public final class AlphaCompatibilityAdapter {
    private static final Pattern ALPHA_PLACEHOLDER_PATTERN =
            Pattern.compile("^player\\d{0,4}$", Pattern.CASE_INSENSITIVE);

    private final String configuredUsername;

    public AlphaCompatibilityAdapter(String configuredUsername) {
        this.configuredUsername = configuredUsername != null ? configuredUsername.trim() : "";
    }

    public String getConfiguredUsername() {
        return configuredUsername;
    }

    public boolean hasConfiguredUsername() {
        return !configuredUsername.isEmpty();
    }

    public static boolean isAlphaPlaceholderUsername(String username) {
        if (username == null) {
            return false;
        }
        String trimmed = username.trim();
        return !trimmed.isEmpty() && ALPHA_PLACEHOLDER_PATTERN.matcher(trimmed).matches();
    }

    /**
     * Resolves the effective Minecraft username for a texture request.
     * In Alpha (or when an Alpha placeholder username is detected), placeholder names
     * like `Player524` are remapped to the launcher's configured username.
     * Beta and early Release clients pass real usernames and are left untouched.
     */
    public String resolveEffectiveUsername(LegacyVersionProfile profile, String requestedUsername) {
        if (requestedUsername == null) {
            return "";
        }
        boolean isAlpha = profile != null && profile.getEra() == LegacyVersionProfile.Era.ALPHA;
        if ((isAlpha || isAlphaPlaceholderUsername(requestedUsername))
                && isAlphaPlaceholderUsername(requestedUsername)
                && hasConfiguredUsername()
                && !configuredUsername.equalsIgnoreCase(requestedUsername)) {
            System.out.println("[CrabLegacyFix][Alpha] Remapped placeholder username '"
                    + requestedUsername + "' -> '" + configuredUsername + "'");
            return configuredUsername;
        }
        return requestedUsername;
    }

    /**
     * Matches Alpha skin and cape URLs:
     * - http(s)://www.minecraft.net/skin/<user>.png
     * - http(s)://minecraft.net/skin/<user>.png
     * - http(s)://www.minecraft.net/cloak/get.jsp?user=<user>
     * - http(s)://minecraft.net/cloak/get.jsp?user=<user>
     * - http(s)://s3.amazonaws.com/MinecraftSkins/<user>.png
     * - http(s)://s3.amazonaws.com/MinecraftCloaks/<user>.png
     */
    public static Match matchAlphaUrl(URL url) {
        if (url == null || url.getHost() == null) {
            return null;
        }
        String lowerHost = url.getHost().toLowerCase(Locale.ROOT);
        String path = url.getPath() != null ? url.getPath() : "";
        String lowerPath = path.toLowerCase(Locale.ROOT);
        String query = url.getQuery();

        if (lowerHost.equals("www.minecraft.net") || lowerHost.equals("minecraft.net")) {
            if (lowerPath.startsWith("/skin/") && lowerPath.endsWith(".png")) {
                String user = extractPngName(path, "/skin/");
                return LegacyUrlMatcher.validUser(user) ? new Match(TextureKind.SKIN, user) : null;
            }
            if (lowerPath.equals("/cloak/get.jsp") && query != null) {
                String user = extractQueryParam(query, "user");
                return LegacyUrlMatcher.validUser(user) ? new Match(TextureKind.CAPE, user) : null;
            }
            return null;
        }

        if (lowerHost.equals("s3.amazonaws.com")) {
            if (lowerPath.startsWith("/minecraftskins/") && lowerPath.endsWith(".png")) {
                String user = extractPngName(path, "/MinecraftSkins/");
                return LegacyUrlMatcher.validUser(user) ? new Match(TextureKind.SKIN, user) : null;
            }
            if (lowerPath.startsWith("/minecraftcloaks/") && lowerPath.endsWith(".png")) {
                String user = extractPngName(path, "/MinecraftCloaks/");
                return LegacyUrlMatcher.validUser(user) ? new Match(TextureKind.CAPE, user) : null;
            }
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
                if (k.equalsIgnoreCase(key)) {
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
}
