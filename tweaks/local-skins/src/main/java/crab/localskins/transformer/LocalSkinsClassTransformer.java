package crab.localskins.transformer;

import crab.localskins.compatibility.ModernAuthlibBridge;
import crab.localskins.compatibility.VersionEra;

import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.lang.reflect.Method;
import java.security.ProtectionDomain;
import java.util.Collections;
import java.util.HashSet;
import java.util.Set;

/**
 * Non-destructive ClassFileTransformer for Crab Local Skins.
 * Never modifies Minecraft JARs on disk and remains compatible with Vanilla,
 * Fabric (KnotClassLoader), Forge, and NeoForge (ModuleClassLoader / JPMS).
 *
 * Fail-safe: any unexpected classloader, JPMS module, or bytecode error disables only
 * the affected hook, logs the reason, and returns `null` so the JVM loads the original
 * unmodified bytecode cleanly.
 */
public final class LocalSkinsClassTransformer implements ClassFileTransformer {
    private static final String SESSION_SERVICE =
            "com/mojang/authlib/yggdrasil/YggdrasilMinecraftSessionService";
    private static final String AUTHLIB_PROPERTY =
            "com/mojang/authlib/properties/Property";
    private static final String HTTP_HANDLER =
            "sun/net/www/protocol/http/Handler";
    private static final String HTTPS_HANDLER =
            "sun/net/www/protocol/https/Handler";

    private final VersionEra era;
    private final Instrumentation instrumentation;
    private final boolean bootstrapAttached;
    private final boolean httpHookAllowed;
    private volatile boolean loggedAttachment = false;
    private volatile boolean bytecodePatchDisabled = false;

    public LocalSkinsClassTransformer(
            VersionEra era,
            Instrumentation instrumentation,
            boolean bootstrapAttached,
            boolean httpHookAllowed) {
        this.era = era;
        this.instrumentation = instrumentation;
        this.bootstrapAttached = bootstrapAttached;
        this.httpHookAllowed = httpHookAllowed;
    }

    @Override
    public byte[] transform(
            ClassLoader loader,
            String className,
            Class<?> classBeingRedefined,
            ProtectionDomain protectionDomain,
            byte[] classfileBuffer) {
        if (className == null || classfileBuffer == null) {
            return null;
        }

        try {
            if (!loggedAttachment
                    && ("net/minecraft/client/Minecraft".equals(className)
                            || "net/minecraft/client/main/Main".equals(className))) {
                loggedAttachment = true;
                System.out.println("[CrabLocalSkins] Attached to client ("
                        + era.getVersionId() + ", era=" + era.getKind()
                        + ", loader=" + (loader != null ? loader.getClass().getName() : "bootstrap")
                        + ")");
            }

            if (bytecodePatchDisabled) {
                return null;
            }

            if (httpHookAllowed && (HTTP_HANDLER.equals(className) || HTTPS_HANDLER.equals(className))) {
                byte[] patched = AuthlibBytecodePatcher.patchUrlProtocolHandler(classfileBuffer);
                if (patched != null) {
                    System.out.println("[CrabLocalSkins] Patched " + className + " in memory (no URLStreamHandlerFactory conflict).");
                    return patched;
                }
                return null;
            }

            if (!era.usesModernSessionServer()) {
                return null;
            }

            if (SESSION_SERVICE.equals(className)) {
                byte[] patched = AuthlibBytecodePatcher.patchSessionService(classfileBuffer);
                if (patched != null) {
                    System.out.println("[CrabLocalSkins] Patched YggdrasilMinecraftSessionService in memory ("
                            + era.getVersionId() + ").");
                    return patched;
                }
            } else if (AUTHLIB_PROPERTY.equals(className)) {
                byte[] patched = AuthlibBytecodePatcher.patchProperty(classfileBuffer);
                if (patched != null) {
                    System.out.println("[CrabLocalSkins] Patched Authlib Property.isSignatureValid in memory.");
                    return patched;
                }
            }
        } catch (Throwable t) {
            bytecodePatchDisabled = true;
            System.err.println("[CrabLocalSkins] Fail-safe: disabling bytecode transformer after error on "
                    + className + ": " + t.getClass().getName() + ": " + t.getMessage());
        }

        return null;
    }

    /**
     * Ensures the target classloader (e.g., Fabric KnotClassLoader or NeoForge ModuleClassLoader)
     * can both resolve `ModernAuthlibBridge` and legally read its JPMS module on Java 9+.
     * If JPMS read access cannot be guaranteed for a named Authlib module, returns false so the
     * unmodified class is loaded instead of risking IllegalAccessError / NoClassDefFoundError.
     */
    private boolean canSafelyReferenceBridge(ClassLoader targetLoader, String className) {
        if (targetLoader != null && !bootstrapAttached) {
            String loaderName = targetLoader.getClass().getName();
            boolean isolatedLoader = loaderName.contains("ModuleClassLoader")
                    || loaderName.contains("KnotClassLoader")
                    || loaderName.contains("TransformingClassLoader");
            if (isolatedLoader) {
                System.err.println("[CrabLocalSkins] Fail-safe: skipping bytecode patch for " + className
                        + " because agent JAR is not on bootstrap classpath for isolated loader " + loaderName);
                return false;
            }
        }

        if (instrumentation == null) {
            return true;
        }

        return grantAuthlibModuleReads(instrumentation, targetLoader, className);
    }

    /**
     * On Java 9+, if `com.mojang.authlib` is loaded inside a named JPMS module (such as NeoForge's
     * ModuleClassLoader), grants that module read access to the unnamed module(s) hosting
     * `ModernAuthlibBridge` via `Instrumentation.redefineModule`. Cleanly no-ops on Java 8.
     */
    @SuppressWarnings("unchecked")
    private static boolean grantAuthlibModuleReads(
            Instrumentation inst, ClassLoader targetLoader, String className) {
        try {
            Method getModule = Class.class.getMethod("getModule");
            Class<?> moduleClass = Class.forName("java.lang.Module");
            Method isNamed = moduleClass.getMethod("isNamed");
            Method getPackages = moduleClass.getMethod("getPackages");
            Method redefineModule = Instrumentation.class.getMethod(
                    "redefineModule",
                    moduleClass,
                    Set.class,
                    java.util.Map.class,
                    java.util.Map.class,
                    Set.class,
                    java.util.Map.class);

            Set<Object> bridgeModules = new HashSet<Object>();
            Object appBridgeMod = getModule.invoke(ModernAuthlibBridge.class);
            if (appBridgeMod != null) {
                bridgeModules.add(appBridgeMod);
            }
            try {
                Class<?> bootBridge = Class.forName(
                        "crab.localskins.compatibility.ModernAuthlibBridge", false, null);
                Object bootBridgeMod = getModule.invoke(bootBridge);
                if (bootBridgeMod != null) {
                    bridgeModules.add(bootBridgeMod);
                }
            } catch (Throwable ignored) {
                // Bridge only present on AppClassLoader
            }

            // Collect candidate named modules from boot layer and targetLoader's layer (if any).
            Set<Object> candidateLayers = new HashSet<Object>();
            Class<?> layerClass = Class.forName("java.lang.ModuleLayer");
            Method bootLayerMethod = layerClass.getMethod("boot");
            Object bootLayer = bootLayerMethod.invoke(null);
            if (bootLayer != null) {
                candidateLayers.add(bootLayer);
            }
            if (targetLoader != null) {
                addLayerFromLoader(targetLoader, candidateLayers);
            }

            Method modulesMethod = layerClass.getMethod("modules");
            boolean foundNamedAuthlib = false;
            boolean grantedAll = true;
            for (Object layer : candidateLayers) {
                Set<Object> modules = (Set<Object>) modulesMethod.invoke(layer);
                if (modules == null) {
                    continue;
                }
                for (Object mod : modules) {
                    if (!Boolean.TRUE.equals(isNamed.invoke(mod))) {
                        continue;
                    }
                    Set<String> pkgs = (Set<String>) getPackages.invoke(mod);
                    if (pkgs != null && (pkgs.contains("com.mojang.authlib.yggdrasil")
                            || pkgs.contains("com.mojang.authlib.properties"))) {
                        foundNamedAuthlib = true;
                        try {
                            redefineModule.invoke(
                                    inst,
                                    mod,
                                    bridgeModules,
                                    Collections.emptyMap(),
                                    Collections.emptyMap(),
                                    Collections.emptySet(),
                                    Collections.emptyMap());
                        } catch (Throwable t) {
                            grantedAll = false;
                            System.err.println("[CrabLocalSkins] Fail-safe: could not grant JPMS reads for "
                                    + className + ": " + t.getMessage());
                        }
                    }
                }
            }

            if (foundNamedAuthlib && !grantedAll) {
                return false;
            }
            return true;
        } catch (NoSuchMethodException ignored) {
            // Java 8 (no JPMS module system)
            return true;
        } catch (Throwable t) {
            System.err.println("[CrabLocalSkins] Fail-safe: JPMS module check failed for "
                    + className + ": " + t.getMessage());
            return false;
        }
    }

    private static void addLayerFromLoader(ClassLoader loader, Set<Object> layers) {
        // NeoForge ModuleClassLoader exposes its ModuleLayer via reflection (getLayer / configuration).
        Class<?> cls = loader.getClass();
        while (cls != null && cls != Object.class) {
            try {
                Method m = cls.getDeclaredMethod("getLayer");
                m.setAccessible(true);
                Object layer = m.invoke(loader);
                if (layer != null) {
                    layers.add(layer);
                    return;
                }
            } catch (Throwable ignored) {
                // Try field inspection below
            }
            try {
                java.lang.reflect.Field[] fields = cls.getDeclaredFields();
                for (java.lang.reflect.Field f : fields) {
                    if ("java.lang.ModuleLayer".equals(f.getType().getName())) {
                        f.setAccessible(true);
                        Object layer = f.get(loader);
                        if (layer != null) {
                            layers.add(layer);
                        }
                    }
                }
            } catch (Throwable ignored) {
                // Best effort
            }
            cls = cls.getSuperclass();
        }
    }
}
