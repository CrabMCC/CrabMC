package crab.legacyfix;

import crab.legacyfix.cache.TextureCache;
import crab.legacyfix.compatibility.AlphaCompatibilityAdapter;
import crab.legacyfix.compatibility.LegacyVersionProfile;
import crab.legacyfix.services.MojangProfileService;
import crab.legacyfix.transformer.LegacyClassTransformer;
import crab.legacyfix.transformer.LegacyUrlStreamHandlerFactory;

import java.io.File;
import java.lang.instrument.Instrumentation;
import java.net.URL;

/**
 * Entry point for the Crab Legacy Fix Java Agent.
 * Loaded automatically by Crab Launcher via `-javaagent:crab-legacy-fix.jar=...`
 * for compatible Alpha, Beta, and legacy Release Minecraft versions when enabled.
 */
public final class LegacyFixAgent {
    private static volatile boolean initialized = false;

    private LegacyFixAgent() {}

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

        String versionId = System.getProperty("crab.legacyfix.version", "");
        String cachePath = System.getProperty("crab.legacyfix.cacheDir", "");
        String configuredUsername = System.getProperty("crab.legacyfix.username", "");

        if (agentArgs != null && !agentArgs.trim().isEmpty()) {
            String[] pairs = agentArgs.split(",");
            for (String pair : pairs) {
                int eq = pair.indexOf('=');
                if (eq > 0) {
                    String k = pair.substring(0, eq).trim();
                    String v = pair.substring(eq + 1).trim();
                    if ("version".equals(k) && !v.isEmpty()) {
                        versionId = v;
                    } else if ("cacheDir".equals(k) && !v.isEmpty()) {
                        cachePath = v;
                    } else if ("username".equals(k) && !v.isEmpty()) {
                        configuredUsername = v;
                    }
                }
            }
        }

        LegacyVersionProfile profile = LegacyVersionProfile.detect(versionId);
        if (!profile.isLegacySupported()) {
            System.out.println("[CrabLegacyFix] Skipping modern Minecraft version: " + profile.getVersionId());
            return;
        }

        File cacheDir = cachePath.isEmpty()
                ? new File(System.getProperty("java.io.tmpdir"), "crab-legacy-fix-cache")
                : new File(cachePath);
        TextureCache cache = new TextureCache(cacheDir);
        MojangProfileService service = new MojangProfileService();
        AlphaCompatibilityAdapter alphaAdapter = new AlphaCompatibilityAdapter(configuredUsername);

        if (inst != null) {
            inst.addTransformer(new LegacyClassTransformer(profile), false);
        }

        try {
            URL.setURLStreamHandlerFactory(
                    new LegacyUrlStreamHandlerFactory(profile, cache, service, alphaAdapter));
            System.out.println("[CrabLegacyFix] Initialized for Minecraft "
                    + profile.getVersionId() + " (" + profile.getEra()
                    + ", alphaUserRemap=" + alphaAdapter.hasConfiguredUsername() + ")");
        } catch (Error err) {
            System.err.println("[CrabLegacyFix] URLStreamHandlerFactory was already set: " + err.getMessage());
        }
    }
}
