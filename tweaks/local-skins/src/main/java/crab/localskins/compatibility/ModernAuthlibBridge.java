package crab.localskins.compatibility;

import crab.localskins.textures.LocalTextureStore;

import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.UUID;

/**
 * Runtime bridge invoked from transformed Authlib methods on modern Minecraft
 * (1.20.2 - 1.21.x - 26.3+, Vanilla / Fabric / Forge / NeoForge).
 *
 * Supports both:
 * - Authlib 7.x (MC 1.21.9 / 26.x) where GameProfile & Property are Java records (`id()`, `name()`, `signature()`).
 * - Authlib 1.5 - 6.x (MC 1.7.6 - 1.21.8) where GameProfile uses `getId()`, `getName()` and Property uses `getSignature()` or `signature()`.
 */
public final class ModernAuthlibBridge {
    private static volatile LocalTextureStore activeStore;
    private static volatile boolean loggedInjection = false;

    private ModernAuthlibBridge() {}

    public static void setActiveStore(LocalTextureStore store) {
        activeStore = store;
    }

    /**
     * Called at the start of YggdrasilMinecraftSessionService.getPackedTextures(GameProfile).
     * If the GameProfile belongs to the offline player configured in Crab Launcher, returns a
     * signed Authlib Property("textures", base64Payload, rsaSignature) so SkinManager loads
     * the local skin and cape even when IntegratedServer or an offline server provides an empty PropertyMap.
     */
    public static Object tryGetLocalTexturesProperty(Object gameProfile) {
        LocalTextureStore store = activeStore;
        if (store == null || !store.hasSkin() || gameProfile == null) {
            return null;
        }
        try {
            if (!matchesOfflineProfile(gameProfile, store)) {
                return null;
            }
            ClassLoader cl = gameProfile.getClass().getClassLoader();
            Class<?> propClass = Class.forName("com.mojang.authlib.properties.Property", false, cl);
            Constructor<?> ctor = propClass.getConstructor(String.class, String.class, String.class);

            String base64 = ModernSessionAdapter.buildTexturesBase64(store);
            String sig = ModernSessionAdapter.signBase64Payload(base64);
            Object prop = ctor.newInstance("textures", base64, sig);

            if (!loggedInjection) {
                loggedInjection = true;
                System.out.println("[CrabLocalSkins] Injected local textures property into Authlib for '"
                        + store.getUsername() + "' (slim=" + store.isSlimModel()
                        + ", cape=" + store.hasCape() + ")");
            }
            return prop;
        } catch (Throwable t) {
            System.err.println("[CrabLocalSkins] Failed to construct Authlib Property: " + t.getMessage());
            return null;
        }
    }

    /**
     * Called at the start of com.mojang.authlib.properties.Property.isSignatureValid(PublicKey).
     * Returns true ONLY for properties signed by this agent's ephemeral RSA key during this session.
     */
    public static boolean isOurSignedProperty(Object property) {
        if (property == null) {
            return false;
        }
        try {
            String sig = invokeStringGetter(property, "signature", "getSignature");
            return ModernSessionAdapter.isIssuedSignature(sig);
        } catch (Throwable ignored) {
            return false;
        }
    }

    private static boolean matchesOfflineProfile(Object gameProfile, LocalTextureStore store) {
        UUID profileUuid = invokeUuidGetter(gameProfile, "id", "getId");
        if (profileUuid != null && !store.getUuidUndashed().isEmpty()) {
            String norm = LocalTextureStore.normalizeUuid(profileUuid.toString());
            if (norm.equals(store.getUuidUndashed())) {
                return true;
            }
        }
        String profileName = invokeStringGetter(gameProfile, "name", "getName");
        if (profileName != null && !store.getUsername().isEmpty()) {
            if (profileName.equalsIgnoreCase(store.getUsername())) {
                return true;
            }
        }
        return false;
    }

    private static UUID invokeUuidGetter(Object target, String primary, String fallback) {
        Object result = invokeNoArg(target, primary);
        if (result == null) {
            result = invokeNoArg(target, fallback);
        }
        return (result instanceof UUID) ? (UUID) result : null;
    }

    private static String invokeStringGetter(Object target, String primary, String fallback) {
        Object result = invokeNoArg(target, primary);
        if (result == null) {
            result = invokeNoArg(target, fallback);
        }
        return (result instanceof String) ? (String) result : null;
    }

    private static Object invokeNoArg(Object target, String methodName) {
        try {
            Method m = target.getClass().getMethod(methodName);
            return m.invoke(target);
        } catch (Throwable ignored) {
            return null;
        }
    }
}
