package com.mojang.authlib;

import java.util.UUID;

/** Test-only stub matching Authlib 7.x / MC 26.3 GameProfile (id/name + getId/getName). */
public final class GameProfile {
    private final UUID id;
    private final String name;

    public GameProfile(UUID id, String name) {
        this.id = id;
        this.name = name;
    }

    public UUID id() {
        return id;
    }

    public String name() {
        return name;
    }

    public UUID getId() {
        return id;
    }

    public String getName() {
        return name;
    }
}
