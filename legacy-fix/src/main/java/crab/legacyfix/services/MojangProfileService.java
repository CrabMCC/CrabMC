package crab.legacyfix.services;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * Resolves official Minecraft player skins and capes directly through Mojang's official APIs:
 * 1. https://api.mojang.com/users/profiles/minecraft/{username}
 * 2. https://sessionserver.mojang.com/session/minecraft/profile/{uuid}
 * 3. https://textures.minecraft.net/texture/{hash}
 *
 * Uses only the standard Java 8 library (zero external dependencies) and never calls unofficial proxies.
 */
public final class MojangProfileService {
    private static final String MOJANG_USER_API = "https://api.mojang.com/users/profiles/minecraft/";
    private static final String MOJANG_SESSION_API = "https://sessionserver.mojang.com/session/minecraft/profile/";
    private static final int CONNECT_TIMEOUT_MS = 6000;
    private static final int READ_TIMEOUT_MS = 8000;
    private static final int MAX_RESPONSE_BYTES = 512 * 1024;

    private static final Pattern ID_PATTERN = Pattern.compile("\"id\"\\s*:\\s*\"([0-9a-fA-F]{32})\"");
    private static final Pattern TEXTURES_PROP_PATTERN = Pattern.compile(
            "\"name\"\\s*:\\s*\"textures\"[^}]*?\"value\"\\s*:\\s*\"([A-Za-z0-9+/=\\r\\n]+)\"");
    private static final Pattern SKIN_BLOCK_PATTERN = Pattern.compile(
            "\"SKIN\"\\s*:\\s*\\{(.*?)\\}(?:\\s*,|\\s*\\})", Pattern.DOTALL);
    private static final Pattern CAPE_BLOCK_PATTERN = Pattern.compile(
            "\"CAPE\"\\s*:\\s*\\{(.*?)\\}(?:\\s*,|\\s*\\})", Pattern.DOTALL);
    private static final Pattern URL_FIELD_PATTERN = Pattern.compile("\"url\"\\s*:\\s*\"([^\"]+)\"");
    private static final Pattern SLIM_MODEL_PATTERN = Pattern.compile("\"model\"\\s*:\\s*\"slim\"");

    public static final class ResolvedTextures {
        public final String skinUrl;
        public final boolean slimModel;
        public final String capeUrl;

        public ResolvedTextures(String skinUrl, boolean slimModel, String capeUrl) {
            this.skinUrl = skinUrl;
            this.slimModel = slimModel;
            this.capeUrl = capeUrl;
        }
    }

    public ResolvedTextures resolvePlayerTextures(String username) {
        try {
            String encodedUser = URLEncoder.encode(username, "UTF-8");
            String userJson = httpGetString(MOJANG_USER_API + encodedUser);
            if (userJson == null) {
                return null;
            }
            Matcher idMatcher = ID_PATTERN.matcher(userJson);
            if (!idMatcher.find()) {
                return null;
            }
            String uuid = idMatcher.group(1);

            String profileJson = httpGetString(MOJANG_SESSION_API + uuid);
            if (profileJson == null) {
                return null;
            }
            Matcher propMatcher = TEXTURES_PROP_PATTERN.matcher(profileJson);
            if (!propMatcher.find()) {
                return null;
            }
            String base64Value = propMatcher.group(1);
            byte[] decodedBytes = decodeBase64(base64Value);
            if (decodedBytes == null) {
                return null;
            }
            String texturesJson = new String(decodedBytes, StandardCharsets.UTF_8);
            return parseTexturesPayload(texturesJson);
        } catch (Exception ignored) {
            return null;
        }
    }

    public static ResolvedTextures parseTexturesPayload(String texturesJson) {
        if (texturesJson == null || texturesJson.isEmpty()) {
            return null;
        }
        String skinUrl = null;
        boolean slim = false;
        String capeUrl = null;

        Matcher skinMatcher = SKIN_BLOCK_PATTERN.matcher(texturesJson);
        if (skinMatcher.find()) {
            String block = skinMatcher.group(1);
            Matcher u = URL_FIELD_PATTERN.matcher(block);
            if (u.find()) {
                skinUrl = normalizeTextureUrl(u.group(1));
            }
            slim = SLIM_MODEL_PATTERN.matcher(block).find();
        }

        Matcher capeMatcher = CAPE_BLOCK_PATTERN.matcher(texturesJson);
        if (capeMatcher.find()) {
            String block = capeMatcher.group(1);
            Matcher u = URL_FIELD_PATTERN.matcher(block);
            if (u.find()) {
                capeUrl = normalizeTextureUrl(u.group(1));
            }
        }

        if (skinUrl == null && capeUrl == null) {
            return null;
        }
        return new ResolvedTextures(skinUrl, slim, capeUrl);
    }

    public byte[] downloadTextureBytes(String textureUrl) {
        if (textureUrl == null || textureUrl.isEmpty()) {
            return null;
        }
        return httpGetBytes(normalizeTextureUrl(textureUrl));
    }

    private static String normalizeTextureUrl(String raw) {
        if (raw.startsWith("http://textures.minecraft.net/")) {
            return "https://" + raw.substring("http://".length());
        }
        return raw;
    }

    private static String httpGetString(String urlStr) {
        byte[] bytes = httpGetBytes(urlStr);
        return bytes != null ? new String(bytes, StandardCharsets.UTF_8) : null;
    }

    private static byte[] httpGetBytes(String urlStr) {
        HttpURLConnection conn = null;
        InputStream in = null;
        try {
            URL url = new URL(urlStr);
            conn = (HttpURLConnection) url.openConnection();
            conn.setRequestMethod("GET");
            conn.setConnectTimeout(CONNECT_TIMEOUT_MS);
            conn.setReadTimeout(READ_TIMEOUT_MS);
            conn.setInstanceFollowRedirects(true);
            conn.setRequestProperty("User-Agent", "CrabLegacyFix/0.1");

            int status = conn.getResponseCode();
            if (status != HttpURLConnection.HTTP_OK) {
                return null;
            }
            in = conn.getInputStream();
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[4096];
            int total = 0;
            int n;
            while ((n = in.read(buf)) != -1) {
                total += n;
                if (total > MAX_RESPONSE_BYTES) {
                    return null;
                }
                out.write(buf, 0, n);
            }
            return out.toByteArray();
        } catch (IOException ignored) {
            return null;
        } finally {
            if (in != null) {
                try {
                    in.close();
                } catch (IOException ignored) {
                }
            }
            if (conn != null) {
                conn.disconnect();
            }
        }
    }

    /**
     * Pure Java 8-compatible RFC 4648 Base64 decoder.
     */
    public static byte[] decodeBase64(String input) {
        if (input == null) {
            return null;
        }
        ByteArrayOutputStream out = new ByteArrayOutputStream(input.length() * 3 / 4);
        int buf = 0;
        int bits = 0;
        for (int i = 0; i < input.length(); i++) {
            char c = input.charAt(i);
            if (c == ' ' || c == '\r' || c == '\n' || c == '\t') {
                continue;
            }
            if (c == '=') {
                break;
            }
            int val;
            if (c >= 'A' && c <= 'Z') {
                val = c - 'A';
            } else if (c >= 'a' && c <= 'z') {
                val = c - 'a' + 26;
            } else if (c >= '0' && c <= '9') {
                val = c - '0' + 52;
            } else if (c == '+' || c == '-') {
                val = 62;
            } else if (c == '/' || c == '_') {
                val = 63;
            } else {
                return null;
            }
            buf = (buf << 6) | val;
            bits += 6;
            if (bits >= 8) {
                bits -= 8;
                out.write((buf >> bits) & 0xFF);
            }
        }
        return out.toByteArray();
    }
}
