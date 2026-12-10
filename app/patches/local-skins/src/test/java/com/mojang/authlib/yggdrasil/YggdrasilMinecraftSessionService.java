package com.mojang.authlib.yggdrasil;

import com.mojang.authlib.GameProfile;
import com.mojang.authlib.properties.Property;

/** Test-only stub matching Authlib 6.x/7.x YggdrasilMinecraftSessionService.getPackedTextures. */
public final class YggdrasilMinecraftSessionService {
    public Property getPackedTextures(GameProfile profile) {
        // Branch inside original body to guarantee StackMapTable exists and is verified by JVM
        if (profile == null) {
            return null;
        }
        return null;
    }
}
