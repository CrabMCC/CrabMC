package crab.localskins.transformer;

import crab.localskins.compatibility.LegacyHttpAdapter;
import crab.localskins.compatibility.ModernSessionAdapter;
import crab.localskins.compatibility.VersionEra;
import crab.localskins.textures.LocalTextureStore;
import crab.localskins.textures.LocalTextureURLConnection;

import java.io.IOException;
import java.lang.reflect.Method;
import java.net.Proxy;
import java.net.URL;
import java.net.URLConnection;
import java.net.URLStreamHandler;
import java.net.URLStreamHandlerFactory;

/**
 * Intercepts HTTP/HTTPS texture and profile requests for the offline account and fulfills
 * them instantly from LocalTextureStore, delegating all other URLs to the JVM defaults.
 */
public final class LocalUrlStreamHandlerFactory implements URLStreamHandlerFactory {
    private final VersionEra era;
    private final LocalTextureStore store;
    private final URLStreamHandler defaultHttpHandler;
    private final URLStreamHandler defaultHttpsHandler;

    public LocalUrlStreamHandlerFactory(VersionEra era, LocalTextureStore store) {
        this.era = era;
        this.store = store;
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

    private URLConnection tryIntercept(URL url) {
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
            this.openConnProxyMethod = findProtectedMethod(
                    delegate.getClass(), "openConnection", URL.class, Proxy.class);
        }

        @Override
        protected URLConnection openConnection(URL url) throws IOException {
            URLConnection local = tryIntercept(url);
            if (local != null) {
                return local;
            }
            return invokeDelegate(url, null);
        }

        @Override
        protected URLConnection openConnection(URL url, Proxy proxy) throws IOException {
            URLConnection local = tryIntercept(url);
            if (local != null) {
                return local;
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
            } catch (Throwable t) {
                System.err.println("[CrabLocalSkins] Could not access " + current.getName() + "." + name + ": " + t.getMessage());
                return null;
            }
        }
        return null;
    }
}
