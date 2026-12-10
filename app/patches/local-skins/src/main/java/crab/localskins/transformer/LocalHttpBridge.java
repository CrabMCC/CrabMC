package crab.localskins.transformer;

import crab.localskins.compatibility.LegacyHttpAdapter;
import crab.localskins.compatibility.ModernSessionAdapter;
import crab.localskins.compatibility.VersionEra;
import crab.localskins.textures.LocalTextureStore;
import crab.localskins.textures.LocalTextureURLConnection;

import java.net.URL;
import java.net.URLConnection;

/**
 * Runtime HTTP/HTTPS interception bridge invoked directly from transformed
 * `sun.net.www.protocol.http.Handler` and `sun.net.www.protocol.https.Handler` methods.
 *
 * Unlike `URL.setURLStreamHandlerFactory`, this never claims the JVM's single global
 * URLStreamHandlerFactory slot, remaining 100% compatible with NeoForge SecureJarHandler
 * (`cpw.mods.cl.ModuleClassLoader.<clinit>`), Forge, Fabric, Quilt, and mods.
 */
public final class LocalHttpBridge {
    private static volatile VersionEra activeEra;
    private static volatile LocalTextureStore activeStore;
    private static volatile boolean interceptionDisabled = false;

    private LocalHttpBridge() {}

    public static void configure(VersionEra era, LocalTextureStore store) {
        activeEra = era;
        activeStore = store;
        interceptionDisabled = false;
    }

    /**
     * Called from `sun.net.www.protocol.http.Handler.openConnection` and
     * `sun.net.www.protocol.https.Handler.openConnection`.
     * Returns a local in-memory {@link LocalTextureURLConnection} for matching offline
     * skin/cape/profile requests, or `null` to delegate untouched to the JVM handler.
     */
    public static URLConnection tryOpenLocalConnection(URL url) {
        if (interceptionDisabled || url == null) {
            return null;
        }
        VersionEra era = activeEra;
        LocalTextureStore store = activeStore;
        if (era == null || store == null || !store.hasAnyTexture()) {
            return null;
        }
        try {
            // 1. Legacy HTTP skin/cape URLs (Alpha, Beta, Releases 1.0 - 1.7.5)
            LegacyHttpAdapter.ResponseKind legacy = LegacyHttpAdapter.match(url, era, store);
            if (legacy == LegacyHttpAdapter.ResponseKind.SKIN) {
                System.out.println("[CrabLocalSkins] Serving local legacy SKIN for " + store.getUsername());
                return new LocalTextureURLConnection(url, store.getSkinBytes(), "image/png");
            }
            if (legacy == LegacyHttpAdapter.ResponseKind.CAPE) {
                System.out.println("[CrabLocalSkins] Serving local legacy CAPE for " + store.getUsername());
                return new LocalTextureURLConnection(url, store.getCapeBytes(), "image/png");
            }

            // 2. Modern Sessionserver + Mojang Public Keys + textures.minecraft.net (1.7.6 - 26.3+)
            ModernSessionAdapter.MatchKind modern = ModernSessionAdapter.match(url, store);
            if (modern == ModernSessionAdapter.MatchKind.PROFILE_JSON) {
                System.out.println("[CrabLocalSkins] Serving local profile JSON for " + store.getUsername());
                return new LocalTextureURLConnection(
                        url, ModernSessionAdapter.buildProfileJson(store), "application/json");
            }
            if (modern == ModernSessionAdapter.MatchKind.PUBLIC_KEYS_JSON) {
                System.out.println("[CrabLocalSkins] Serving local Authlib public keys JSON");
                return new LocalTextureURLConnection(
                        url, ModernSessionAdapter.buildPublicKeysJson(), "application/json");
            }
            if (modern == ModernSessionAdapter.MatchKind.USERNAME_LOOKUP_JSON) {
                System.out.println("[CrabLocalSkins] Serving local profile lookup JSON for " + store.getUsername());
                return new LocalTextureURLConnection(
                        url, ModernSessionAdapter.buildUsernameLookupJson(store), "application/json");
            }
            if (modern == ModernSessionAdapter.MatchKind.SKIN_PNG) {
                System.out.println("[CrabLocalSkins] Serving local SKIN PNG for " + store.getUsername());
                return new LocalTextureURLConnection(url, store.getSkinBytes(), "image/png");
            }
            if (modern == ModernSessionAdapter.MatchKind.CAPE_PNG) {
                System.out.println("[CrabLocalSkins] Serving local CAPE PNG for " + store.getUsername());
                return new LocalTextureURLConnection(url, store.getCapeBytes(), "image/png");
            }
            return null;
        } catch (Throwable t) {
            interceptionDisabled = true;
            System.err.println("[CrabLocalSkins] Fail-safe: disabling HTTP texture interception after error on "
                    + url + ": " + t.getClass().getName() + ": " + t.getMessage());
            return null;
        }
    }
}
