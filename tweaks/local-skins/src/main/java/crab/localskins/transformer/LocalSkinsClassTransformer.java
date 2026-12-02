package crab.localskins.transformer;

import crab.localskins.compatibility.VersionEra;

import java.lang.instrument.ClassFileTransformer;
import java.security.ProtectionDomain;

/**
 * Non-destructive ClassFileTransformer for Crab Local Skins.
 * Never modifies Minecraft JARs on disk and remains compatible with Vanilla,
 * Fabric (KnotClassLoader), Forge, and NeoForge (ModLauncher).
 *
 * On modern Minecraft versions (1.7.6 - 1.21.x - 26.3+), patches Authlib's unobfuscated
 * `YggdrasilMinecraftSessionService.getPackedTextures` and `Property.isSignatureValid`
 * in memory so local offline skins and capes load seamlessly in Singleplayer, LAN, and offline servers.
 */
public final class LocalSkinsClassTransformer implements ClassFileTransformer {
    private static final String SESSION_SERVICE =
            "com/mojang/authlib/yggdrasil/YggdrasilMinecraftSessionService";
    private static final String AUTHLIB_PROPERTY =
            "com/mojang/authlib/properties/Property";

    private final VersionEra era;
    private volatile boolean loggedAttachment = false;

    public LocalSkinsClassTransformer(VersionEra era) {
        this.era = era;
    }

    @Override
    public byte[] transform(
            ClassLoader loader,
            String className,
            Class<?> classBeingRedefined,
            ProtectionDomain protectionDomain,
            byte[] classfileBuffer) {
        if (className == null) {
            return null;
        }

        if (!loggedAttachment
                && ("net/minecraft/client/Minecraft".equals(className)
                        || "net/minecraft/client/main/Main".equals(className))) {
            loggedAttachment = true;
            System.out.println("[CrabLocalSkins] Attached to client ("
                    + era.getVersionId() + ", era=" + era.getKind() + ")");
        }

        if (era.usesModernSessionServer()) {
            if (SESSION_SERVICE.equals(className)) {
                byte[] patched = AuthlibBytecodePatcher.patchSessionService(classfileBuffer);
                if (patched != null) {
                    System.out.println("[CrabLocalSkins] Patched YggdrasilMinecraftSessionService.getPackedTextures in memory.");
                    return patched;
                }
            } else if (AUTHLIB_PROPERTY.equals(className)) {
                byte[] patched = AuthlibBytecodePatcher.patchProperty(classfileBuffer);
                if (patched != null) {
                    System.out.println("[CrabLocalSkins] Patched Authlib Property.isSignatureValid in memory.");
                    return patched;
                }
            }
        }

        return null;
    }
}
