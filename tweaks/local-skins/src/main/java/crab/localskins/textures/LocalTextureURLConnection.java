package crab.localskins.textures;

import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;

/**
 * In-memory HttpURLConnection returning local skin/cape PNG bytes or synthetic profile JSON
 * with zero network latency.
 */
public final class LocalTextureURLConnection extends HttpURLConnection {
    private final byte[] payload;
    private final String contentType;

    public LocalTextureURLConnection(URL url, byte[] payload, String contentType) {
        super(url);
        this.payload = payload;
        this.contentType = contentType;
    }

    @Override
    public void connect() {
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
        return payload != null ? HTTP_OK : HTTP_NOT_FOUND;
    }

    @Override
    public String getResponseMessage() {
        return payload != null ? "OK" : "Not Found";
    }

    @Override
    public String getContentType() {
        return payload != null ? contentType : "text/plain";
    }

    @Override
    public int getContentLength() {
        return payload != null ? payload.length : 0;
    }

    @Override
    public long getContentLengthLong() {
        return payload != null ? payload.length : 0L;
    }

    @Override
    public String getHeaderField(String name) {
        if (name == null) {
            return null;
        }
        if ("content-type".equalsIgnoreCase(name)) {
            return getContentType();
        }
        if ("content-length".equalsIgnoreCase(name)) {
            return Long.toString(getContentLengthLong());
        }
        return super.getHeaderField(name);
    }

    @Override
    public InputStream getInputStream() throws IOException {
        if (payload == null) {
            throw new IOException("Local texture not available for " + url);
        }
        return new ByteArrayInputStream(payload);
    }

    @Override
    public InputStream getErrorStream() {
        if (payload != null) {
            return null;
        }
        return new ByteArrayInputStream(new byte[0]);
    }
}
