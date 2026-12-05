package crab.localskins.textures;

import crab.localskins.compatibility.VersionEra;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.security.MessageDigest;

/**
 * Loads and holds the offline player's local skin and optional cape textures in memory
 * for instant, zero-latency client-side serving without network dependencies.
 */
public final class LocalTextureStore {
    private final String username;
    private final String uuidUndashed;
    private final boolean slimModel;
    private final byte[] skinBytes;
    private final byte[] capeBytes;
    private final String skinHash;
    private final String capeHash;

    public LocalTextureStore(
            String username,
            String uuid,
            boolean slimModel,
            byte[] skinBytes,
            byte[] capeBytes) {
        this.username = username != null ? username.trim() : "";
        this.uuidUndashed = normalizeUuid(uuid);
        this.slimModel = slimModel;
        this.skinBytes = skinBytes;
        this.capeBytes = capeBytes;
        this.skinHash = sha256Hex(skinBytes);
        this.capeHash = sha256Hex(capeBytes);
    }

    public static LocalTextureStore loadFromDisk(
            String username,
            String uuid,
            boolean slimModel,
            String skinPath,
            String capePath,
            VersionEra era) {
        byte[] rawSkin = readFile(skinPath);
        byte[] preparedSkin = LocalSkinProcessor.prepareSkinBytes(
                rawSkin, slimModel, era.requiresLegacy64x32Skin());

        byte[] rawCape = readFile(capePath);
        byte[] preparedCape = LocalSkinProcessor.prepareCapeBytes(
                rawCape, era.requiresLegacy64x32Skin());

        return new LocalTextureStore(username, uuid, slimModel, preparedSkin, preparedCape);
    }

    public String getUsername() {
        return username;
    }

    public String getUuidUndashed() {
        return uuidUndashed;
    }

    public boolean isSlimModel() {
        return slimModel;
    }

    public byte[] getSkinBytes() {
        return skinBytes;
    }

    public byte[] getCapeBytes() {
        return capeBytes;
    }

    public boolean hasSkin() {
        return skinBytes != null && skinBytes.length > 0;
    }

    public boolean hasCape() {
        return capeBytes != null && capeBytes.length > 0;
    }

    public boolean hasAnyTexture() {
        return hasSkin() || hasCape();
    }

    public String getSkinHash() {
        return skinHash;
    }

    public String getCapeHash() {
        return capeHash;
    }

    public static String normalizeUuid(String raw) {
        if (raw == null) {
            return "";
        }
        return raw.trim().replace("-", "").toLowerCase(java.util.Locale.ROOT);
    }

    private static String sha256Hex(byte[] data) {
        if (data == null || data.length == 0) {
            return "";
        }
        try {
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            byte[] digest = md.digest(data);
            char[] hex = new char[digest.length * 2];
            char[] digits = "0123456789abcdef".toCharArray();
            for (int i = 0; i < digest.length; i++) {
                int v = digest[i] & 0xFF;
                hex[i * 2] = digits[v >>> 4];
                hex[i * 2 + 1] = digits[v & 0x0F];
            }
            return new String(hex);
        } catch (Exception e) {
            return Integer.toHexString(java.util.Arrays.hashCode(data));
        }
    }

    private static byte[] readFile(String path) {
        if (path == null || path.trim().isEmpty()) {
            return null;
        }
        File file = new File(path.trim());
        if (!file.isFile()) {
            return null;
        }
        FileInputStream in = null;
        try {
            in = new FileInputStream(file);
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[4096];
            int n;
            while ((n = in.read(buf)) != -1) {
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
        }
    }
}
