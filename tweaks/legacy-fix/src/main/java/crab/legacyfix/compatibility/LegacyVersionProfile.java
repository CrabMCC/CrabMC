package crab.legacyfix.compatibility;

import java.util.Locale;

/**
 * Identifies the legacy Minecraft era and version-specific texture requirements.
 * Only targets Alpha, Beta, and early Release versions (up to 1.7.5) that rely on
 * discontinued Mojang / Amazon S3 skin and cape endpoints.
 */
public final class LegacyVersionProfile {
    public enum Era {
        ALPHA,
        BETA,
        RELEASE_LEGACY,
        MODERN
    }

    private final String versionId;
    private final Era era;
    private final boolean convertModernSkinsTo64x32;

    private LegacyVersionProfile(String versionId, Era era, boolean convertModernSkinsTo64x32) {
        this.versionId = versionId;
        this.era = era;
        this.convertModernSkinsTo64x32 = convertModernSkinsTo64x32;
    }

    public static LegacyVersionProfile detect(String rawVersionId) {
        if (rawVersionId == null || rawVersionId.trim().isEmpty()) {
            return new LegacyVersionProfile("unknown", Era.RELEASE_LEGACY, true);
        }
        String id = rawVersionId.trim();
        String lower = id.toLowerCase(Locale.ROOT);

        if (lower.startsWith("a") || lower.startsWith("alpha") || lower.startsWith("inf-")
                || lower.startsWith("in-") || lower.startsWith("c0.") || lower.startsWith("rd-")) {
            return new LegacyVersionProfile(id, Era.ALPHA, true);
        }
        if (lower.startsWith("b") || lower.startsWith("beta")) {
            return new LegacyVersionProfile(id, Era.BETA, true);
        }

        // Parse semantic Release versions (1.0 through 1.7.5 require legacy skin/cape restoration
        // and 64x32 skin format; 1.7.6+ uses UUID sessionserver and 1.8+ supports 64x64 skins).
        String[] parts = lower.split("[^0-9]+");
        if (parts.length >= 2) {
            try {
                int major = Integer.parseInt(parts[0]);
                int minor = Integer.parseInt(parts[1]);
                int patch = parts.length >= 3 && !parts[2].isEmpty() ? Integer.parseInt(parts[2]) : 0;
                if (major == 1 && (minor < 7 || (minor == 7 && patch <= 5))) {
                    return new LegacyVersionProfile(id, Era.RELEASE_LEGACY, true);
                }
            } catch (NumberFormatException ignored) {
                // Fall through to modern
            }
        }
        return new LegacyVersionProfile(id, Era.MODERN, false);
    }

    public String getVersionId() {
        return versionId;
    }

    public Era getEra() {
        return era;
    }

    public boolean isLegacySupported() {
        return era != Era.MODERN;
    }

    public boolean shouldConvertSkinsTo64x32() {
        return convertModernSkinsTo64x32;
    }
}
