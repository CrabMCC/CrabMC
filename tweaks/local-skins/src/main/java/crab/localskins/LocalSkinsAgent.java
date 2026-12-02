package crab.localskins;

import crab.localskins.compatibility.ModernAuthlibBridge;
import crab.localskins.compatibility.VersionEra;
import crab.localskins.textures.LocalTextureStore;
import crab.localskins.transformer.LocalSkinsClassTransformer;
import crab.localskins.transformer.LocalUrlStreamHandlerFactory;

import java.lang.instrument.Instrumentation;
import java.lang.reflect.Method;
import java.net.URL;
import java.util.Collections;
import java.util.HashMap;
import java.util.Map;
import java.util.Set;

/**
 * Entry point for the Crab Local Skins Java Agent.
 * Loaded automatically by Crab Launcher ONLY for offline accounts that have a custom local skin configured.
 * Never loaded for Microsoft accounts.
 */
public final class LocalSkinsAgent {
    private static volatile boolean initialized = false;

    private LocalSkinsAgent() {}

    public static void premain(String agentArgs, Instrumentation inst) {
        initialize(agentArgs, inst);
    }

    public static void agentmain(String agentArgs, Instrumentation inst) {
        initialize(agentArgs, inst);
    }

    private static synchronized void initialize(String agentArgs, Instrumentation inst) {
        if (initialized) {
            return;
        }
        initialized = true;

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

        if (!store.hasSkin()) {
            System.err.println("[CrabLocalSkins] No readable local skin file found; agent staying inactive.");
            return;
        }

        ModernAuthlibBridge.setActiveStore(store);

        if (inst != null) {
            openJavaBaseHttpPackages(inst);
            inst.addTransformer(new LocalSkinsClassTransformer(era), false);
        }

        try {
            URL.setURLStreamHandlerFactory(new LocalUrlStreamHandlerFactory(era, store));
            System.out.println("[CrabLocalSkins] Initialized for offline player '"
                    + store.getUsername() + "' on Minecraft " + era.getVersionId()
                    + " (" + era.getKind() + ", variant=" + (slim ? "slim" : "classic")
                    + ", cape=" + store.hasCape() + ")");
        } catch (Error err) {
            System.err.println("[CrabLocalSkins] URLStreamHandlerFactory was already set: " + err.getMessage());
        }
    }

    /**
     * On Java 9-25 (Minecraft 1.17 - 26.3+), uses Instrumentation.redefineModule via reflection
     * to open `sun.net.www.protocol.http` and `sun.net.www.protocol.https` from `java.base` to
     * this agent's module so LocalUrlStreamHandlerFactory can delegate non-intercepted URLs
     * without hitting InaccessibleObjectException (JEP 403).
     * Cleanly no-ops on Java 8.
     */
    private static void openJavaBaseHttpPackages(Instrumentation inst) {
        try {
            Method getModule = Class.class.getMethod("getModule");
            Object javaBaseModule = getModule.invoke(URL.class);
            Object agentModule = getModule.invoke(LocalUrlStreamHandlerFactory.class);
            if (javaBaseModule == null || agentModule == null) {
                return;
            }
            Class<?> moduleClass = Class.forName("java.lang.Module");
            Method redefineModule = Instrumentation.class.getMethod(
                    "redefineModule",
                    moduleClass,
                    Set.class,
                    Map.class,
                    Map.class,
                    Set.class,
                    Map.class);
            Set<Object> targets = Collections.singleton(agentModule);
            Map<String, Set<Object>> extraOpens = new HashMap<String, Set<Object>>();
            extraOpens.put("sun.net.www.protocol.http", targets);
            extraOpens.put("sun.net.www.protocol.https", targets);
            redefineModule.invoke(
                    inst,
                    javaBaseModule,
                    Collections.emptySet(),
                    Collections.emptyMap(),
                    extraOpens,
                    Collections.emptySet(),
                    Collections.emptyMap());
        } catch (NoSuchMethodException ignored) {
            // Java 8 (no module system)
        } catch (Throwable t) {
            System.err.println("[CrabLocalSkins] Could not open java.base HTTP packages: " + t.getMessage());
        }
    }
}
