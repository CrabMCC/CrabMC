package crab.legacyfix.transformer;

import crab.legacyfix.compatibility.LegacyVersionProfile;

import java.lang.instrument.ClassFileTransformer;
import java.security.ProtectionDomain;

/**
 * Non-destructive ClassFileTransformer registered by Crab Legacy Fix.
 * Never mutates JAR files on disk and provides version-aware runtime diagnostics
 * without interfering with modern Minecraft versions or Microsoft authentication.
 */
public final class LegacyClassTransformer implements ClassFileTransformer {
    private final LegacyVersionProfile profile;
    private volatile boolean loggedClientClass = false;

    public LegacyClassTransformer(LegacyVersionProfile profile) {
        this.profile = profile;
    }

    @Override
    public byte[] transform(
            ClassLoader loader,
            String className,
            Class<?> classBeingRedefined,
            ProtectionDomain protectionDomain,
            byte[] classfileBuffer) {
        if (!loggedClientClass && className != null
                && ("net/minecraft/client/Minecraft".equals(className)
                        || "net/minecraft/client/MinecraftApplet".equals(className))) {
            loggedClientClass = true;
            System.out.println("[CrabLegacyFix] Attached to legacy client ("
                    + profile.getVersionId() + ", era=" + profile.getEra() + ")");
        }
        // URL-level interception handles Alpha/Beta/1.0-1.7.5 uniformly regardless of obfuscation.
        return null;
    }
}
