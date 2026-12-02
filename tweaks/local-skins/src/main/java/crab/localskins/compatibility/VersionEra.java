package crab.localskins.compatibility;

import java.util.Locale;

/**
 * Classifies the Minecraft version era for Crab Local Skins so the right skin format
 * (64x32 vs 64x64) and HTTP/Session interception adapter are selected automatically.
 */
public final class VersionEra {
    public enum Kind {
        ALPHA,
        BETA,
        RELEASE_LEGACY,      // 1.0 - 1.7.5 (legacy HTTP URLs + 64x32 skins)
        RELEASE_1_7_MODERN,  // 1.7.6 - 1.7.10 (UUID sessionserver + 64x32 skins)
        MODERN               // 1.8 - 1.21+ (UUID sessionserver + 64x64/64x32 skins, Vanilla/Fabric/Forge/NeoForge)
    }

    private final String versionId;
    private final Kind kind;

    private VersionEra(String versionId, Kind kind) {
        this.versionId = versionId;
        this.kind = kind;
    }

    public static VersionEra detect(String rawVersionId) {
        if (rawVersionId == null || rawVersionId.trim().isEmpty()) {
            return new VersionEra("unknown", Kind.MODERN);
        }
        String id = rawVersionId.trim();
        String lower = id.toLowerCase(Locale.ROOT);

        if (lower.startsWith("a") || lower.startsWith("alpha") || lower.startsWith("inf-")
                || lower.startsWith("in-") || lower.startsWith("c0.") || lower.startsWith("rd-")) {
            return new VersionEra(id, Kind.ALPHA);
        }
        if (lower.startsWith("b") || lower.startsWith("beta")) {
            return new VersionEra(id, Kind.BETA);
        }

        String[] parts = lower.split("[^0-9]+");
        if (parts.length >= 2) {
            try {
                int major = Integer.parseInt(parts[0]);
                int minor = Integer.parseInt(parts[1]);
                int patch = parts.length >= 3 && !parts[2].isEmpty() ? Integer.parseInt(parts[2]) : 0;
                if (major == 1) {
                    if (minor < 7 || (minor == 7 && patch <= 5)) {
                        return new VersionEra(id, Kind.RELEASE_LEGACY);
                    }
                    if (minor == 7) {
                        return new VersionEra(id, Kind.RELEASE_1_7_MODERN);
                    }
                }
            } catch (NumberFormatException ignored) {
                // Modern or snapshot
            }
        }
        return new VersionEra(id, Kind.MODERN);
    }

    public String getVersionId() {
        return versionId;
    }

    public Kind getKind() {
        return kind;
    }

    public boolean requiresLegacy64x32Skin() {
        return kind != Kind.MODERN;
    }

    public boolean usesLegacyHttpUrls() {
        return kind == Kind.ALPHA || kind == Kind.BETA || kind == Kind.RELEASE_LEGACY;
    }

    public boolean usesModernSessionServer() {
        return kind == Kind.RELEASE_1_7_MODERN || kind == Kind.MODERN;
    }
}
