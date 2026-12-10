package crab.legacyfix.textures;

import crab.legacyfix.cache.TextureCache;
import crab.legacyfix.compatibility.AlphaCompatibilityAdapter;
import crab.legacyfix.compatibility.LegacyUrlMatcher;
import crab.legacyfix.compatibility.LegacyUrlMatcher.TextureKind;
import crab.legacyfix.compatibility.LegacyVersionProfile;
import crab.legacyfix.services.MojangProfileService;
import crab.legacyfix.services.MojangProfileService.ResolvedTextures;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;

/**
 * Custom HttpURLConnection that transparently fulfills legacy Minecraft skin and cape requests
 * using official Mojang APIs, local caching, and 64x64 -> 64x32 texture conversion.
 */
public final class LegacyTextureURLConnection extends HttpURLConnection {
    private final LegacyUrlMatcher.Match match;
    private final LegacyVersionProfile profile;
    private final TextureCache cache;
    private final MojangProfileService service;
    private final AlphaCompatibilityAdapter alphaAdapter;

    private boolean resolved = false;
    private byte[] payload = null;
    private String effectiveUsername = "";

    public LegacyTextureURLConnection(
            URL url,
            LegacyUrlMatcher.Match match,
            LegacyVersionProfile profile,
            TextureCache cache,
            MojangProfileService service,
            AlphaCompatibilityAdapter alphaAdapter) {
        super(url);
        this.match = match;
        this.profile = profile;
        this.cache = cache;
        this.service = service;
        this.alphaAdapter = alphaAdapter;
    }

    @Override
    public void connect() {
        ensureResolved();
        this.connected = true;
    }

    @Override
    public void disconnect() {
        this.connected = false;
    }

    @Override
    public boolean usingProxy() {
        return false;
    }

    @Override
    public int getResponseCode() {
        ensureResolved();
        return payload != null ? HTTP_OK : HTTP_NOT_FOUND;
    }

    @Override
    public String getResponseMessage() {
        ensureResolved();
        return payload != null ? "OK" : "Not Found";
    }

    @Override
    public String getContentType() {
        ensureResolved();
        return payload != null ? "image/png" : "text/plain";
    }

    @Override
    public int getContentLength() {
        ensureResolved();
        return payload != null ? payload.length : 0;
    }

    @Override
    public InputStream getInputStream() throws IOException {
        ensureResolved();
        if (payload == null) {
            throw new IOException("Texture not found for player: " + effectiveUsername);
        }
        return new ByteArrayInputStream(payload);
    }

    @Override
    public InputStream getErrorStream() {
        ensureResolved();
        if (payload != null) {
            return null;
        }
        return new ByteArrayInputStream(new byte[0]);
    }

    private synchronized void ensureResolved() {
        if (resolved) {
            return;
        }
        resolved = true;

        TextureKind kind = match.getKind();
        String requested = match.getUsername();
        String username = alphaAdapter != null
                ? alphaAdapter.resolveEffectiveUsername(profile, requested)
                : requested;
        this.effectiveUsername = username;

        System.out.println("[CrabLegacyFix] Intercepted " + kind + " request: " + url
                + " (user=" + username + ")");

        TextureCache.LookupResult cached = cache.get(kind, username);
        if (cached.hit) {
            this.payload = cached.bytes;
            System.out.println("[CrabLegacyFix] Cache "
                    + (cached.bytes != null ? "HIT (" + cached.bytes.length + " bytes)" : "NEGATIVE HIT (404)")
                    + " for " + kind + " user=" + username);
            return;
        }

        ResolvedTextures textures = service.resolvePlayerTextures(username);
        if (textures == null) {
            System.out.println("[CrabLegacyFix] Mojang profile/textures not found for user=" + username + " -> HTTP 404");
            cache.put(kind, username, null);
            return;
        }

        byte[] processed = null;
        if (kind == TextureKind.SKIN && textures.skinUrl != null) {
            byte[] raw = service.downloadTextureBytes(textures.skinUrl);
            processed = SkinConverter.convertSkinForLegacy(
                    raw, textures.slimModel, profile.shouldConvertSkinsTo64x32());
            if (processed != null) {
                System.out.println("[CrabLegacyFix] Resolved SKIN for user=" + username
                        + " (slim=" + textures.slimModel + ", legacy64x32=" + profile.shouldConvertSkinsTo64x32()
                        + ", bytes=" + processed.length + ") -> HTTP 200");
            } else {
                System.out.println("[CrabLegacyFix] Failed to download/convert SKIN for user=" + username + " -> HTTP 404");
            }
        } else if (kind == TextureKind.CAPE && textures.capeUrl != null) {
            byte[] raw = service.downloadTextureBytes(textures.capeUrl);
            processed = SkinConverter.normalizeCapeForLegacy(raw);
            if (processed != null) {
                System.out.println("[CrabLegacyFix] Resolved CAPE for user=" + username
                        + " (bytes=" + processed.length + ") -> HTTP 200");
            } else {
                System.out.println("[CrabLegacyFix] Failed to download/normalize CAPE for user=" + username + " -> HTTP 404");
            }
        } else {
            System.out.println("[CrabLegacyFix] Player " + username + " has no " + kind + " -> HTTP 404");
        }

        cache.put(kind, username, processed);
        this.payload = processed;
    }
}
