package crab.legacyfix.cache;

import crab.legacyfix.compatibility.LegacyUrlMatcher.TextureKind;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Locale;
import java.util.concurrent.ConcurrentHashMap;

/**
 * Local in-memory and disk cache for processed legacy skins and capes.
 * Includes short TTL negative caching to avoid hammering Mojang endpoints for missing profiles.
 */
public final class TextureCache {
    private static final long POSITIVE_TTL_MS = 30L * 60L * 1000L; // 30 minutes
    private static final long NEGATIVE_TTL_MS = 5L * 60L * 1000L;  // 5 minutes

    private static final class MemoryEntry {
        final byte[] bytes; // null means negative cache hit (not found)
        final long expiresAt;

        MemoryEntry(byte[] bytes, long expiresAt) {
            this.bytes = bytes;
            this.expiresAt = expiresAt;
        }
    }

    private final File cacheDir;
    private final ConcurrentHashMap<String, MemoryEntry> memory = new ConcurrentHashMap<String, MemoryEntry>();

    public TextureCache(File cacheDir) {
        this.cacheDir = cacheDir;
        if (this.cacheDir != null && !this.cacheDir.exists()) {
            this.cacheDir.mkdirs();
        }
    }

    public static final class LookupResult {
        public final boolean hit;
        public final byte[] bytes; // null if negative hit

        private LookupResult(boolean hit, byte[] bytes) {
            this.hit = hit;
            this.bytes = bytes;
        }

        public static LookupResult miss() {
            return new LookupResult(false, null);
        }

        public static LookupResult found(byte[] bytes) {
            return new LookupResult(true, bytes);
        }

        public static LookupResult notFound() {
            return new LookupResult(true, null);
        }
    }

    public LookupResult get(TextureKind kind, String username) {
        String key = cacheKey(kind, username);
        long now = System.currentTimeMillis();

        MemoryEntry mem = memory.get(key);
        if (mem != null) {
            if (now < mem.expiresAt) {
                return mem.bytes != null ? LookupResult.found(mem.bytes) : LookupResult.notFound();
            }
            memory.remove(key);
        }

        File file = diskFile(key);
        if (file != null && file.isFile()) {
            long age = now - file.lastModified();
            if (age >= 0 && age < POSITIVE_TTL_MS) {
                byte[] diskBytes = readFile(file);
                if (diskBytes != null && diskBytes.length > 0) {
                    memory.put(key, new MemoryEntry(diskBytes, now + POSITIVE_TTL_MS));
                    return LookupResult.found(diskBytes);
                }
            }
        }

        return LookupResult.miss();
    }

    public void put(TextureKind kind, String username, byte[] pngBytes) {
        String key = cacheKey(kind, username);
        long now = System.currentTimeMillis();
        if (pngBytes == null || pngBytes.length == 0) {
            memory.put(key, new MemoryEntry(null, now + NEGATIVE_TTL_MS));
            return;
        }
        memory.put(key, new MemoryEntry(pngBytes, now + POSITIVE_TTL_MS));
        File file = diskFile(key);
        if (file != null) {
            writeFileAtomic(file, pngBytes);
        }
    }

    private String cacheKey(TextureKind kind, String username) {
        return kind.name().toLowerCase(Locale.ROOT) + ":" + username.toLowerCase(Locale.ROOT);
    }

    private File diskFile(String key) {
        if (cacheDir == null) {
            return null;
        }
        return new File(cacheDir, sha1Hex(key) + ".png");
    }

    private static byte[] readFile(File file) {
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

    private static void writeFileAtomic(File target, byte[] data) {
        File parent = target.getParentFile();
        if (parent != null && !parent.exists()) {
            parent.mkdirs();
        }
        File tmp = new File(parent, target.getName() + ".tmp");
        FileOutputStream out = null;
        try {
            out = new FileOutputStream(tmp);
            out.write(data);
            out.flush();
            out.close();
            out = null;
            if (target.exists()) {
                target.delete();
            }
            tmp.renameTo(target);
        } catch (IOException ignored) {
            tmp.delete();
        } finally {
            if (out != null) {
                try {
                    out.close();
                } catch (IOException ignored) {
                }
            }
        }
    }

    private static String sha1Hex(String input) {
        try {
            MessageDigest md = MessageDigest.getInstance("SHA-1");
            byte[] digest = md.digest(input.getBytes(StandardCharsets.UTF_8));
            StringBuilder sb = new StringBuilder(digest.length * 2);
            for (byte b : digest) {
                sb.append(Character.forDigit((b >> 4) & 0xF, 16));
                sb.append(Character.forDigit(b & 0xF, 16));
            }
            return sb.toString();
        } catch (Exception e) {
            return Integer.toHexString(input.hashCode());
        }
    }
}
