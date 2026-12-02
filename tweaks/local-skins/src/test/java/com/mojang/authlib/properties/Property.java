package com.mojang.authlib.properties;

import java.security.PublicKey;

/** Test-only stub matching Authlib 6.x/7.x Property with isSignatureValid(PublicKey). */
public final class Property {
    private final String name;
    private final String value;
    private final String signature;

    public Property(String name, String value, String signature) {
        this.name = name;
        this.value = value;
        this.signature = signature;
    }

    public String name() {
        return name;
    }

    public String value() {
        return value;
    }

    public String signature() {
        return signature;
    }

    public boolean isSignatureValid(PublicKey publicKey) {
        // Real implementation checks RSA signature; stub returns false unless patched by agent
        if (publicKey == null || signature == null) {
            return false;
        }
        return false;
    }
}
