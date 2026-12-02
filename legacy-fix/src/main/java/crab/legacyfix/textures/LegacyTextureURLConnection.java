package crab.legacyfix.textures;

import crab.legacyfix.cache.TextureCache;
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

    private boolean resolved = false;
    private byte[] payload = null;

    public LegacyTextureURLConnection(
            URL url,
            LegacyUrlMatcher.Match match,
            LegacyVersionProfile profile,
            TextureCache cache,
            MojangProfileService service) {
        super(url);
        this.match = match;
        this.profile = profile;
        this.cache = cache;
        this.service = service;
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
            throw new IOException("Texture not found for player: " + match.getUsername());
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
        String username = match.getUsername();

        TextureCache.LookupResult cached = cache.get(kind, username);
        if (cached.hit) {
            this.payload = cached.bytes;
            return;
        }

        ResolvedTextures textures = service.resolvePlayerTextures(username);
        if (textures == null) {
            cache.put(kind, username, null);
            return;
        }

        byte[] processed = null;
        if (kind == TextureKind.SKIN && textures.skinUrl != null) {
            byte[] raw = service.downloadTextureBytes(textures.skinUrl);
            processed = SkinConverter.convertSkinForLegacy(
                    raw, textures.slimModel, profile.shouldConvertSkinsTo64x32());
        } else if (kind == TextureKind.CAPE && textures.capeUrl != null) {
            byte[] raw = service.downloadTextureBytes(textures.capeUrl);
            processed = SkinConverter.normalizeCapeForLegacy(raw);
        }

        cache.put(kind, username, processed);
        this.payload = processed;
    }
}
