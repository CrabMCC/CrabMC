package crab.legacyfix.transformer;

import crab.legacyfix.cache.TextureCache;
import crab.legacyfix.compatibility.AlphaCompatibilityAdapter;
import crab.legacyfix.compatibility.LegacyUrlMatcher;
import crab.legacyfix.compatibility.LegacyVersionProfile;
import crab.legacyfix.services.MojangProfileService;
import crab.legacyfix.textures.LegacyTextureURLConnection;

import java.io.IOException;
import java.lang.reflect.Method;
import java.net.Proxy;
import java.net.URL;
import java.net.URLConnection;
import java.net.URLStreamHandler;
import java.net.URLStreamHandlerFactory;

/**
 * Intercepts HTTP/HTTPS URLs opened by legacy Minecraft clients and redirects discontinued
 * skin and cape endpoints to official Mojang services via LegacyTextureURLConnection.
 * All other URLs delegate cleanly to the JVM's standard protocol handlers.
 */
public final class LegacyUrlStreamHandlerFactory implements URLStreamHandlerFactory {
    private final LegacyVersionProfile profile;
    private final TextureCache cache;
    private final MojangProfileService service;
    private final AlphaCompatibilityAdapter alphaAdapter;
    private final URLStreamHandler defaultHttpHandler;
    private final URLStreamHandler defaultHttpsHandler;

    public LegacyUrlStreamHandlerFactory(
            LegacyVersionProfile profile,
            TextureCache cache,
            MojangProfileService service,
            AlphaCompatibilityAdapter alphaAdapter) {
        this.profile = profile;
        this.cache = cache;
        this.service = service;
        this.alphaAdapter = alphaAdapter;
        this.defaultHttpHandler = instantiateDefaultHandler("sun.net.www.protocol.http.Handler");
        this.defaultHttpsHandler = instantiateDefaultHandler("sun.net.www.protocol.https.Handler");
    }

    @Override
    public URLStreamHandler createURLStreamHandler(String protocol) {
        if ("http".equalsIgnoreCase(protocol) && defaultHttpHandler != null) {
            return new InterceptingHandler(defaultHttpHandler);
        }
        if ("https".equalsIgnoreCase(protocol) && defaultHttpsHandler != null) {
            return new InterceptingHandler(defaultHttpsHandler);
        }
        return null;
    }

    private static URLStreamHandler instantiateDefaultHandler(String className) {
        try {
            Class<?> cls = Class.forName(className);
            return (URLStreamHandler) cls.getDeclaredConstructor().newInstance();
        } catch (Throwable ignored) {
            return null;
        }
    }

    private final class InterceptingHandler extends URLStreamHandler {
        private final URLStreamHandler delegate;
        private final Method openConnMethod;
        private final Method openConnProxyMethod;

        InterceptingHandler(URLStreamHandler delegate) {
            this.delegate = delegate;
            this.openConnMethod = findProtectedMethod(delegate.getClass(), "openConnection", URL.class);
            this.openConnProxyMethod = findProtectedMethod(delegate.getClass(), "openConnection", URL.class, Proxy.class);
        }

        @Override
        protected URLConnection openConnection(URL url) throws IOException {
            LegacyUrlMatcher.Match match = LegacyUrlMatcher.match(url);
            if (match != null) {
                return new LegacyTextureURLConnection(url, match, profile, cache, service, alphaAdapter);
            }
            return invokeDelegate(url, null);
        }

        @Override
        protected URLConnection openConnection(URL url, Proxy proxy) throws IOException {
            LegacyUrlMatcher.Match match = LegacyUrlMatcher.match(url);
            if (match != null) {
                return new LegacyTextureURLConnection(url, match, profile, cache, service, alphaAdapter);
            }
            return invokeDelegate(url, proxy);
        }

        private URLConnection invokeDelegate(URL url, Proxy proxy) throws IOException {
            try {
                if (proxy != null && openConnProxyMethod != null) {
                    return (URLConnection) openConnProxyMethod.invoke(delegate, url, proxy);
                }
                if (openConnMethod != null) {
                    return (URLConnection) openConnMethod.invoke(delegate, url);
                }
                throw new IOException("Default URLStreamHandler is unavailable");
            } catch (IOException ioe) {
                throw ioe;
            } catch (Exception e) {
                Throwable cause = e.getCause();
                if (cause instanceof IOException) {
                    throw (IOException) cause;
                }
                throw new IOException("Failed to open connection to " + url, cause != null ? cause : e);
            }
        }
    }

    private static Method findProtectedMethod(Class<?> cls, String name, Class<?>... params) {
        Class<?> current = cls;
        while (current != null) {
            try {
                Method m = current.getDeclaredMethod(name, params);
                m.setAccessible(true);
                return m;
            } catch (NoSuchMethodException ignored) {
                current = current.getSuperclass();
            }
        }
        return null;
    }
}
