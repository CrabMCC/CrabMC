package crab.localskins;

import crab.localskins.compatibility.ModernAuthlibBridge;
import crab.localskins.compatibility.VersionEra;
import crab.localskins.textures.LocalTextureStore;
import crab.localskins.transformer.LocalHttpBridge;
import crab.localskins.transformer.LocalSkinsClassTransformer;

import java.lang.instrument.Instrumentation;
import java.lang.reflect.Method;
import java.net.URL;
import java.util.Collections;
import java.util.Set;

/**
 * Bootstrap-loaded initializer for Crab Local Skins.
 *
 * Uses non-invasive bytecode hooks on `sun.net.www.protocol.http.Handler` and
 * `sun.net.www.protocol.https.Handler` (plus Authlib on 1.7.6+) instead of calling
 * `URL.setURLStreamHandlerFactory`, ensuring 100% compatibility with NeoForge's
 * SecureJarHandler (`cpw.mods.cl.ModuleClassLoader.<clinit>`), Forge, Fabric, and Quilt.
 */
public final class LocalSkinsBootstrap {
    private LocalSkinsBootstrap() {}

    public static void initialize(String agentArgs, Instrumentation inst, boolean bootstrapAttached) {
        String versionId = System.getProperty("crab.localskins.version", "");
        String username = System.getProperty("crab.localskins.username", "");
        String uuid = System.getProperty("crab.localskins.uuid", "");
        String skinPath = System.getProperty("crab.localskins.skinPath", "");
        String variant = System.getProperty("crab.localskins.variant", "classic");
        String capePath = System.getProperty("crab.localskins.capePath", "");

        if (agentArgs != null && !agentArgs.trim().isEmpty()) {
            String[] pairs = agentArgs.split(",");
            for (String pair : pairs) {
                int eq = pair.indexOf('=');
                if (eq > 0) {
                    String k = pair.substring(0, eq).trim();
                    String v = pair.substring(eq + 1).trim();
                    if ("version".equals(k) && !v.isEmpty()) {
                        versionId = v;
                    } else if ("username".equals(k) && !v.isEmpty()) {
                        username = v;
                    } else if ("uuid".equals(k) && !v.isEmpty()) {
                        uuid = v;
                    } else if ("skinPath".equals(k) && !v.isEmpty()) {
                        skinPath = v;
                    } else if ("variant".equals(k) && !v.isEmpty()) {
                        variant = v;
                    } else if ("capePath".equals(k) && !v.isEmpty()) {
                        capePath = v;
                    }
                }
            }
        }

        VersionEra era = VersionEra.detect(versionId);
        boolean slim = "slim".equalsIgnoreCase(variant);
        LocalTextureStore store = LocalTextureStore.loadFromDisk(
                username, uuid, slim, skinPath, capePath, era);

        if (!store.hasAnyTexture()) {
            System.err.println("[CrabLocalSkins] No readable local skin or cape file found; agent staying inactive.");
            return;
        }

        ModernAuthlibBridge.setActiveStore(store);
        LocalHttpBridge.configure(era, store);

        boolean httpHookAllowed = false;
        if (inst != null) {
            httpHookAllowed = grantJavaBaseReadsToBridge(inst);
            inst.addTransformer(
                    new LocalSkinsClassTransformer(era, inst, bootstrapAttached, httpHookAllowed),
                    true);
            if (httpHookAllowed) {
                retransformIfAlreadyLoaded(inst, "sun.net.www.protocol.http.Handler");
                retransformIfAlreadyLoaded(inst, "sun.net.www.protocol.https.Handler");
            } else {
                System.err.println("[CrabLocalSkins] Fail-safe: could not grant java.base JPMS read access; HTTP handler hooks disabled.");
            }
        }

        System.out.println("[CrabLocalSkins] Initialized for offline player '"
                + store.getUsername() + "' on Minecraft " + era.getVersionId()
                + " (" + era.getKind() + ", skin=" + store.hasSkin()
                + ", variant=" + (slim ? "slim" : "classic")
                + ", cape=" + store.hasCape()
                + ", bootstrap=" + bootstrapAttached
                + ", httpHooks=" + httpHookAllowed + ")");
    }

    /**
     * Grants `java.base` read access to the unnamed module hosting `LocalHttpBridge` so
     * transformed `sun.net.www.protocol.http(s).Handler` classes can call it on Java 9-25
     * without IllegalAccessError. Cleanly returns true on Java 8.
     */
    private static boolean grantJavaBaseReadsToBridge(Instrumentation inst) {
        try {
            Method getModule = Class.class.getMethod("getModule");
            Object javaBaseModule = getModule.invoke(URL.class);
            Object bridgeModule = getModule.invoke(LocalHttpBridge.class);
            if (javaBaseModule == null || bridgeModule == null) {
                return true;
            }
            Class<?> moduleClass = Class.forName("java.lang.Module");
            Method redefineModule = Instrumentation.class.getMethod(
                    "redefineModule",
                    moduleClass,
                    Set.class,
                    java.util.Map.class,
                    java.util.Map.class,
                    Set.class,
                    java.util.Map.class);
            redefineModule.invoke(
                    inst,
                    javaBaseModule,
                    Collections.singleton(bridgeModule),
                    Collections.emptyMap(),
                    Collections.emptyMap(),
                    Collections.emptySet(),
                    Collections.emptyMap());
            return true;
        } catch (NoSuchMethodException ignored) {
            // Java 8 (no JPMS)
            return true;
        } catch (Throwable t) {
            System.err.println("[CrabLocalSkins] Fail-safe: redefineModule(java.base) failed: " + t.getMessage());
            return false;
        }
    }

    private static void retransformIfAlreadyLoaded(Instrumentation inst, String className) {
        if (!inst.isRetransformClassesSupported()) {
            return;
        }
        try {
            for (Class<?> loaded : inst.getAllLoadedClasses()) {
                if (className.equals(loaded.getName()) && inst.isModifiableClass(loaded)) {
                    inst.retransformClasses(loaded);
                    return;
                }
            }
        } catch (Throwable t) {
            System.err.println("[CrabLocalSkins] Fail-safe: could not retransform " + className + ": " + t.getMessage());
        }
    }
}
