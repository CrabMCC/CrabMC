package crab.localskins;

import java.io.File;
import java.lang.instrument.Instrumentation;
import java.lang.reflect.Method;
import java.net.URL;
import java.util.jar.JarFile;

/**
 * Minimal entry point for the Crab Local Skins Java Agent.
 * Appends the agent JAR to the Bootstrap ClassLoader BEFORE loading any other `crab.localskins.*`
 * class, preventing loader constraint violations (`LinkageError`) and guaranteeing visibility
 * across isolated modloader classloaders (Fabric KnotClassLoader, NeoForge ModuleClassLoader).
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

        boolean bootstrapAttached = false;
        if (inst != null) {
            bootstrapAttached = appendSelfToBootstrapClassLoader(inst);
        }

        try {
            ClassLoader targetLoader = bootstrapAttached ? null : LocalSkinsAgent.class.getClassLoader();
            Class<?> bootstrapClass = Class.forName(
                    "crab.localskins.LocalSkinsBootstrap", true, targetLoader);
            Method start = bootstrapClass.getMethod(
                    "initialize", String.class, Instrumentation.class, boolean.class);
            start.invoke(null, agentArgs, inst, Boolean.valueOf(bootstrapAttached));
        } catch (Throwable t) {
            Throwable cause = t.getCause() != null ? t.getCause() : t;
            System.err.println("[CrabLocalSkins] Fail-safe: agent initialization aborted: "
                    + cause.getClass().getName() + ": " + cause.getMessage());
        }
    }

    private static boolean appendSelfToBootstrapClassLoader(Instrumentation inst) {
        try {
            URL location = LocalSkinsAgent.class.getProtectionDomain().getCodeSource().getLocation();
            if (location == null) {
                return false;
            }
            File jarFile = new File(location.toURI());
            if (!jarFile.isFile()) {
                return false;
            }
            inst.appendToBootstrapClassLoaderSearch(new JarFile(jarFile));
            return true;
        } catch (Throwable t) {
            System.err.println("[CrabLocalSkins] Could not append agent JAR to bootstrap classloader: "
                    + t.getMessage());
            return false;
        }
    }
}
