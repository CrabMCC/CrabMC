package crab.localskins.compatibility;

import crab.localskins.textures.LocalTextureStore;

import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.util.Collections;
import java.util.HashMap;
import java.util.Map;
import java.util.UUID;
import java.util.function.Function;

/**
 * Runtime bridge invoked from transformed Authlib methods on modern Minecraft
 * (1.7.6 - 1.20.1 - 1.21.x - 26.3+, Vanilla / Fabric / Forge / NeoForge).
 *
 * Supports:
 * - Authlib 7.x (MC 1.21.9 / 26.x) where GameProfile & Property are Java records (`id()`, `name()`, `signature()`).
 * - Authlib 5.x - 6.x (MC 1.20.2 - 1.21.8) via `getPackedTextures(GameProfile)`.
 * - Authlib 1.5 - 4.x (MC 1.7.6 - 1.20.1) via `getTextures(GameProfile, boolean)`.
 * - Shared state across Bootstrap and AppClassLoader (so KnotClassLoader / ModuleClassLoader
 *   always see the same LocalTextureStore and RSA signing keys).
 * - Automatic fail-safe circuit breaker on unexpected linkage or reflection errors.
 */
public final class ModernAuthlibBridge {
    public static final String HOOK_PROP_PACKED = "crab.localskins.hook.packed";
    public static final String HOOK_PROP_MAP = "crab.localskins.hook.map";
    public static final String HOOK_PROP_SIG = "crab.localskins.hook.sig";

    private static volatile LocalTextureStore activeStore;
    private static volatile boolean loggedInjection = false;
    private static volatile boolean bridgeDisabled = false;

    private ModernAuthlibBridge() {}

    public static void setActiveStore(LocalTextureStore store) {
        activeStore = store;
        bridgeDisabled = false;
        registerSystemPropertyHooks();
    }

    /**
     * Publishes standard {@link java.util.function.Function} hooks in {@code System.getProperties()}
     * so transformed Authlib classes only ever reference {@code java.base} types.
     * This prevents {@code NoClassDefFoundError} under Fabric's {@code KnotClassLoader}
     * (which blocks non-JDK classes from JARs not in {@code validParentCodeSources}) as well as
     * JPMS module isolation under NeoForge's {@code ModuleClassLoader}.
     */
    public static void registerSystemPropertyHooks() {
        System.getProperties().put(HOOK_PROP_PACKED, new Function<Object, Object>() {
            @Override
            public Object apply(Object gameProfile) {
                return tryGetLocalTexturesProperty(gameProfile);
            }
        });
        System.getProperties().put(HOOK_PROP_MAP, new Function<Object, Object>() {
            @Override
            public Object apply(Object gameProfile) {
                return tryGetLocalTexturesMap(gameProfile);
            }
        });
        System.getProperties().put(HOOK_PROP_SIG, new Function<Object, Object>() {
            @Override
            public Object apply(Object property) {
                return tryValidateOurSignature(property);
            }
        });
    }

    private static LocalTextureStore resolveStore() {
        LocalTextureStore store = activeStore;
        if (store != null) {
            return store;
        }
        synchronized (ModernAuthlibBridge.class) {
            store = activeStore;
            if (store != null) {
                return store;
            }
            // Fallback for Bootstrap ClassLoader copy when loaded separately from AppClassLoader.
            String versionId = System.getProperty("crab.localskins.version", "");
            String username = System.getProperty("crab.localskins.username", "");
            String uuid = System.getProperty("crab.localskins.uuid", "");
            String skinPath = System.getProperty("crab.localskins.skinPath", "");
            String variant = System.getProperty("crab.localskins.variant", "classic");
            String capePath = System.getProperty("crab.localskins.capePath", "");
            if (username.isEmpty() && uuid.isEmpty()) {
                return null;
            }
            VersionEra era = VersionEra.detect(versionId);
            boolean slim = "slim".equalsIgnoreCase(variant);
            store = LocalTextureStore.loadFromDisk(username, uuid, slim, skinPath, capePath, era);
            activeStore = store;
            return store;
        }
    }

    /**
     * Called at the start of YggdrasilMinecraftSessionService.getPackedTextures(GameProfile)
     * (Minecraft 1.20.2 - 1.21.x - 26.3+).
     */
    public static Object tryGetLocalTexturesProperty(Object gameProfile) {
        if (bridgeDisabled || gameProfile == null) {
            return null;
        }
        LocalTextureStore store = resolveStore();
        if (store == null || !store.hasAnyTexture()) {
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

            logInjectionOnce(store, "getPackedTextures");
            return prop;
        } catch (Throwable t) {
            tripFailSafe("tryGetLocalTexturesProperty", t);
            return null;
        }
    }

    /**
     * Called at the start of YggdrasilMinecraftSessionService.getTextures(GameProfile, boolean)
     * (Minecraft 1.7.6 - 1.20.1 Vanilla / Fabric / Forge).
     */
    @SuppressWarnings({"rawtypes", "unchecked"})
    public static Map tryGetLocalTexturesMap(Object gameProfile) {
        if (bridgeDisabled || gameProfile == null) {
            return null;
        }
        LocalTextureStore store = resolveStore();
        if (store == null || !store.hasAnyTexture()) {
            return null;
        }
        try {
            if (!matchesOfflineProfile(gameProfile, store)) {
                return null;
            }
            ClassLoader cl = gameProfile.getClass().getClassLoader();
            Class<?> texClass = Class.forName(
                    "com.mojang.authlib.minecraft.MinecraftProfileTexture", false, cl);
            Class<?> typeClass = Class.forName(
                    "com.mojang.authlib.minecraft.MinecraftProfileTexture$Type", false, cl);
            Constructor<?> texCtor = texClass.getConstructor(String.class, Map.class);

            Object skinEnum = null;
            Object capeEnum = null;
            Object[] constants = typeClass.getEnumConstants();
            if (constants != null) {
                for (Object constant : constants) {
                    String name = constant.toString();
                    if ("SKIN".equals(name)) {
                        skinEnum = constant;
                    } else if ("CAPE".equals(name)) {
                        capeEnum = constant;
                    }
                }
            }

            Map result = new HashMap();
            if (store.hasSkin() && skinEnum != null) {
                String skinUrl = "https://textures.minecraft.net/texture/" + store.getSkinHash();
                Map<String, String> meta = store.isSlimModel()
                        ? Collections.singletonMap("model", "slim")
                        : null;
                result.put(skinEnum, texCtor.newInstance(skinUrl, meta));
            }
            if (store.hasCape() && capeEnum != null) {
                String capeUrl = "https://textures.minecraft.net/texture/" + store.getCapeHash();
                result.put(capeEnum, texCtor.newInstance(capeUrl, null));
            }
            if (result.isEmpty()) {
                return null;
            }

            logInjectionOnce(store, "getTextures");
            return result;
        } catch (Throwable t) {
            tripFailSafe("tryGetLocalTexturesMap", t);
            return null;
        }
    }

    /**
     * Called via {@link #HOOK_PROP_SIG} at the start of {@code Property.isSignatureValid(PublicKey)}.
     * Returns {@link Boolean#TRUE} ONLY for properties signed by this agent's ephemeral RSA key,
     * or {@code null} to fall through to Authlib's original verification logic.
     */
    public static Object tryValidateOurSignature(Object property) {
        return isOurSignedProperty(property) ? Boolean.TRUE : null;
    }

    /**
     * Called at the start of com.mojang.authlib.properties.Property.isSignatureValid(PublicKey).
     * Returns true ONLY for properties signed by this agent's ephemeral RSA key during this session.
     */
    public static boolean isOurSignedProperty(Object property) {
        if (bridgeDisabled || property == null) {
            return false;
        }
        try {
            String sig = invokeStringGetter(property, "signature", "getSignature");
            return ModernSessionAdapter.isIssuedSignature(sig);
        } catch (Throwable t) {
            tripFailSafe("isOurSignedProperty", t);
            return false;
        }
    }

    private static void logInjectionOnce(LocalTextureStore store, String hookName) {
        if (!loggedInjection) {
            loggedInjection = true;
            System.out.println("[CrabLocalSkins] Injected local textures via " + hookName
                    + " for '" + store.getUsername() + "' (skin=" + store.hasSkin()
                    + ", slim=" + store.isSlimModel()
                    + ", cape=" + store.hasCape() + ")");
        }
    }

    private static void tripFailSafe(String stage, Throwable t) {
        if (!bridgeDisabled) {
            bridgeDisabled = true;
            System.err.println("[CrabLocalSkins] Fail-safe: disabling Authlib bridge after error in "
                    + stage + ": " + t.getClass().getName() + ": " + t.getMessage());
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
