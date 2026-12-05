package crab.localskins.compatibility;

import crab.localskins.textures.LocalTextureStore;

import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.Signature;
import java.util.Collections;
import java.util.Locale;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Modern Minecraft (1.7.6 - 1.21.x - 26.3+, Vanilla / Fabric / Forge / NeoForge) adapter.
 *
 * Handles:
 * 1. Sessionserver profile queries (`sessionserver.mojang.com/session/minecraft/profile/<uuid>`)
 *    with a real SHA1withRSA-signed `textures` property using an ephemeral in-memory RSA KeyPair.
 * 2. Mojang Services public keys (`api.minecraftservices.com/publickeys`) returning our ephemeral
 *    RSA public key so Authlib 4.x-7.x (MC 1.19.3-26.3+) cryptographically validates our textures.
 * 3. Username/UUID lookup endpoints (`api.mojang.com` / `api.minecraftservices.com`).
 * 4. Content-hashed texture URLs on `textures.minecraft.net/texture/<sha256>` so Minecraft's
 *    `assets/skins` disk cache never serves stale textures when the user switches local skins/capes.
 */
public final class ModernSessionAdapter {
    public enum MatchKind {
        PROFILE_JSON,
        SKIN_PNG,
        CAPE_PNG,
        PUBLIC_KEYS_JSON,
        USERNAME_LOOKUP_JSON
    }

    private static final String TEXTURE_PATH_PREFIX = "/texture/";
    private static final String LEGACY_SKIN_PATH_PREFIX = "/texture/crab-local-skin-";
    private static final String LEGACY_CAPE_PATH_PREFIX = "/texture/crab-local-cape-";

    private static final String SHARED_KEYPAIR_PROP = "crab.localskins.internal.keypair";
    private static final String SHARED_SIGNATURES_PROP = "crab.localskins.internal.signatures";

    private static volatile KeyPair ephemeralKeyPair;
    private static volatile Set<String> issuedSignatures;

    private ModernSessionAdapter() {}

    public static MatchKind match(URL url, LocalTextureStore store) {
        if (url == null || url.getHost() == null || store == null) {
            return null;
        }
        String host = url.getHost().toLowerCase(Locale.ROOT);
        String path = url.getPath() != null ? url.getPath() : "";
        String lowerPath = path.toLowerCase(Locale.ROOT);
        String uuid = store.getUuidUndashed();
        String usernameLower = store.getUsername().toLowerCase(Locale.ROOT);

        // 1. Mojang Services public keys (Authlib 4.x-7.x / MC 1.19.3-26.3+)
        if (host.equals("api.minecraftservices.com")) {
            if (lowerPath.equals("/publickeys") || lowerPath.equals("/publickeys/")) {
                return MatchKind.PUBLIC_KEYS_JSON;
            }
            String lookupNamePrefix = "/minecraft/profile/lookup/name/";
            if (!usernameLower.isEmpty() && lowerPath.startsWith(lookupNamePrefix)) {
                String requestedName = stripTrailingSlash(lowerPath.substring(lookupNamePrefix.length()));
                if (requestedName.equals(usernameLower) && store.hasAnyTexture()) {
                    return MatchKind.USERNAME_LOOKUP_JSON;
                }
            }
            String lookupUuidPrefix = "/minecraft/profile/lookup/";
            if (!uuid.isEmpty() && lowerPath.startsWith(lookupUuidPrefix)) {
                String requestedUuid = LocalTextureStore.normalizeUuid(
                        stripTrailingSlash(lowerPath.substring(lookupUuidPrefix.length())));
                if (requestedUuid.equals(uuid) && store.hasAnyTexture()) {
                    return MatchKind.USERNAME_LOOKUP_JSON;
                }
            }
            return null;
        }

        // 2. Mojang API username -> UUID lookup
        if (host.equals("api.mojang.com")) {
            String usersPrefix = "/users/profiles/minecraft/";
            if (!usernameLower.isEmpty() && lowerPath.startsWith(usersPrefix)) {
                String requestedName = stripTrailingSlash(lowerPath.substring(usersPrefix.length()));
                if (requestedName.equals(usernameLower) && store.hasAnyTexture()) {
                    return MatchKind.USERNAME_LOOKUP_JSON;
                }
            }
            return null;
        }

        if (uuid.isEmpty()) {
            return null;
        }

        // 3. Sessionserver profile lookup:
        //    https://sessionserver.mojang.com/session/minecraft/profile/<uuid>[?unsigned=false]
        if (host.equals("sessionserver.mojang.com")) {
            String prefix = "/session/minecraft/profile/";
            if (lowerPath.startsWith(prefix)) {
                String requestedUuid = LocalTextureStore.normalizeUuid(
                        stripTrailingSlash(lowerPath.substring(prefix.length())));
                if (requestedUuid.equals(uuid) && store.hasAnyTexture()) {
                    return MatchKind.PROFILE_JSON;
                }
            }
            return null;
        }

        // 4. Content-hashed texture downloads on Mojang's allowlisted domain:
        if (host.equals("textures.minecraft.net")) {
            String skinHash = store.getSkinHash();
            if (store.hasSkin() && (lowerPath.equals(TEXTURE_PATH_PREFIX + skinHash)
                    || lowerPath.equals(LEGACY_SKIN_PATH_PREFIX + uuid))) {
                return MatchKind.SKIN_PNG;
            }
            String capeHash = store.getCapeHash();
            if (store.hasCape() && (lowerPath.equals(TEXTURE_PATH_PREFIX + capeHash)
                    || lowerPath.equals(LEGACY_CAPE_PATH_PREFIX + uuid))) {
                return MatchKind.CAPE_PNG;
            }
        }
        return null;
    }

    public static String buildTexturesBase64(LocalTextureStore store) {
        String uuid = store.getUuidUndashed();
        String name = escapeJson(store.getUsername());
        String skinUrl = "https://textures.minecraft.net" + TEXTURE_PATH_PREFIX + store.getSkinHash();
        String capeUrl = "https://textures.minecraft.net" + TEXTURE_PATH_PREFIX + store.getCapeHash();

        StringBuilder texJson = new StringBuilder();
        texJson.append("{\"timestamp\":").append(System.currentTimeMillis())
                .append(",\"profileId\":\"").append(uuid)
                .append("\",\"profileName\":\"").append(name)
                .append("\",\"textures\":{");

        boolean wroteAny = false;
        if (store.hasSkin()) {
            texJson.append("\"SKIN\":{\"url\":\"").append(skinUrl).append("\"");
            if (store.isSlimModel()) {
                texJson.append(",\"metadata\":{\"model\":\"slim\"}");
            }
            texJson.append("}");
            wroteAny = true;
        }
        if (store.hasCape()) {
            if (wroteAny) {
                texJson.append(",");
            }
            texJson.append("\"CAPE\":{\"url\":\"").append(capeUrl).append("\"}");
        }
        texJson.append("}}");

        return encodeBase64(texJson.toString().getBytes(StandardCharsets.UTF_8));
    }

    public static String signBase64Payload(String base64Value) {
        if (base64Value == null) {
            return "";
        }
        try {
            KeyPair kp = getOrCreateKeyPair();
            Signature sig = Signature.getInstance("SHA1withRSA");
            sig.initSign(kp.getPrivate());
            sig.update(base64Value.getBytes(StandardCharsets.UTF_8));
            String encoded = encodeBase64(sig.sign());
            getIssuedSignatures().add(encoded);
            return encoded;
        } catch (Exception e) {
            System.err.println("[CrabLocalSkins] Failed to sign textures payload: " + e.getMessage());
            return "";
        }
    }

    public static boolean isIssuedSignature(String signature) {
        return signature != null && !signature.isEmpty() && getIssuedSignatures().contains(signature);
    }

    @SuppressWarnings("unchecked")
    private static Set<String> getIssuedSignatures() {
        Set<String> set = issuedSignatures;
        if (set != null) {
            return set;
        }
        synchronized (System.getProperties()) {
            Object existing = System.getProperties().get(SHARED_SIGNATURES_PROP);
            if (existing instanceof Set<?>) {
                set = (Set<String>) existing;
            } else {
                set = Collections.newSetFromMap(new ConcurrentHashMap<String, Boolean>());
                System.getProperties().put(SHARED_SIGNATURES_PROP, set);
            }
            issuedSignatures = set;
            return set;
        }
    }

    public static byte[] buildProfileJson(LocalTextureStore store) {
        String uuid = store.getUuidUndashed();
        String name = escapeJson(store.getUsername());
        String base64 = buildTexturesBase64(store);
        String signature = signBase64Payload(base64);

        StringBuilder profile = new StringBuilder();
        profile.append("{\"id\":\"").append(uuid)
                .append("\",\"name\":\"").append(name)
                .append("\",\"properties\":[{\"name\":\"textures\",\"value\":\"")
                .append(base64).append("\"");
        if (!signature.isEmpty()) {
            profile.append(",\"signature\":\"").append(signature).append("\"");
        }
        profile.append("}]}");
        return profile.toString().getBytes(StandardCharsets.UTF_8);
    }

    public static byte[] buildPublicKeysJson() {
        KeyPair kp = getOrCreateKeyPair();
        String pubKeyBase64 = encodeBase64(kp.getPublic().getEncoded());
        String json = "{\"playerCertificateKeys\":[{\"publicKey\":\"" + pubKeyBase64
                + "\"}],\"profilePropertyKeys\":[{\"publicKey\":\"" + pubKeyBase64 + "\"}]}";
        return json.getBytes(StandardCharsets.UTF_8);
    }

    public static byte[] buildUsernameLookupJson(LocalTextureStore store) {
        String uuid = store.getUuidUndashed();
        String name = escapeJson(store.getUsername());
        String json = "{\"id\":\"" + uuid + "\",\"name\":\"" + name + "\"}";
        return json.getBytes(StandardCharsets.UTF_8);
    }

    public static KeyPair getOrCreateKeyPair() {
        KeyPair kp = ephemeralKeyPair;
        if (kp != null) {
            return kp;
        }
        synchronized (System.getProperties()) {
            Object existing = System.getProperties().get(SHARED_KEYPAIR_PROP);
            if (existing instanceof KeyPair) {
                ephemeralKeyPair = (KeyPair) existing;
                return ephemeralKeyPair;
            }
            kp = ephemeralKeyPair;
            if (kp == null) {
                try {
                    KeyPairGenerator gen = KeyPairGenerator.getInstance("RSA");
                    gen.initialize(2048);
                    kp = gen.generateKeyPair();
                    ephemeralKeyPair = kp;
                    System.getProperties().put(SHARED_KEYPAIR_PROP, kp);
                } catch (Exception e) {
                    throw new IllegalStateException("RSA KeyPairGenerator unavailable", e);
                }
            }
            return kp;
        }
    }

    private static String stripTrailingSlash(String s) {
        int end = s.length();
        while (end > 0 && s.charAt(end - 1) == '/') {
            end--;
        }
        return s.substring(0, end);
    }

    private static String escapeJson(String s) {
        if (s == null) {
            return "";
        }
        return s.replace("\\", "\\\\").replace("\"", "\\\"");
    }

    private static final char[] B64 =
            "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".toCharArray();

    /**
     * Pure Java 8-compatible RFC 4648 Base64 encoder.
     */
    public static String encodeBase64(byte[] data) {
        StringBuilder sb = new StringBuilder(((data.length + 2) / 3) * 4);
        int i = 0;
        while (i < data.length) {
            int b0 = data[i++] & 0xFF;
            int b1 = i < data.length ? (data[i++] & 0xFF) : -1;
            int b2 = i < data.length ? (data[i++] & 0xFF) : -1;

            sb.append(B64[b0 >> 2]);
            if (b1 < 0) {
                sb.append(B64[(b0 & 0x03) << 4]);
                sb.append("==");
            } else if (b2 < 0) {
                sb.append(B64[((b0 & 0x03) << 4) | (b1 >> 4)]);
                sb.append(B64[(b1 & 0x0F) << 2]);
                sb.append('=');
            } else {
                sb.append(B64[((b0 & 0x03) << 4) | (b1 >> 4)]);
                sb.append(B64[((b1 & 0x0F) << 2) | (b2 >> 6)]);
                sb.append(B64[b2 & 0x3F]);
            }
        }
        return sb.toString();
    }
}
