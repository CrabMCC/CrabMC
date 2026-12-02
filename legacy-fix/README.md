# Crab Legacy Fix

**Crab Legacy Fix** is Crab Launcher's independent Java Agent for restoring discontinued online services — specifically official player skins and capes — in legacy Minecraft: Java Edition versions without permanently modifying original Minecraft JARs or relying on unofficial third-party proxy servers.

## Supported Versions

Crab Legacy Fix automatically activates for legacy versions that predate Mojang's UUID texture system (`sessionserver.mojang.com`):

| Era | Versions | Legacy Endpoints Restored |
|---|---|---|
| **Alpha** | `a1.0.x` – `a1.2.6` (and Classic/Infdev) | `www.minecraft.net/skin/<user>.png`, `www.minecraft.net/cloak/get.jsp?user=<user>` |
| **Beta** | `b1.0` – `b1.8.1` | `www.minecraft.net/skin/<user>.png`, `s3.amazonaws.com/MinecraftSkins/<user>.png`, `MinecraftCloaks/<user>.png` |
| **Early Releases** | `1.0` – `1.7.5` | `s3.amazonaws.com/MinecraftSkins|MinecraftCloaks`, `skins.minecraft.net/MinecraftSkins|MinecraftCloaks` |

Modern versions (`1.7.6+` and all newer releases) already use Mojang's current UUID session server and are never modified or intercepted. Microsoft authentication is completely unaffected.

## Architecture

- `crab.legacyfix.LegacyFixAgent`: `-javaagent` entry point (`premain`), reads version & cache directory configuration, registers `LegacyClassTransformer` and `LegacyUrlStreamHandlerFactory`.
- `crab.legacyfix.compatibility`: Detects legacy Minecraft eras (`LegacyVersionProfile`) and matches discontinued HTTP skin/cape URLs (`LegacyUrlMatcher`).
- `crab.legacyfix.transformer`: Non-destructive `ClassFileTransformer` and `URLStreamHandlerFactory` that transparently intercepts legacy skin/cape HTTP requests while delegating all other HTTP/HTTPS traffic to the JVM's default handlers.
- `crab.legacyfix.services`: Resolves official player UUIDs and signed texture URLs directly from Mojang's official APIs (`api.mojang.com`, `sessionserver.mojang.com`, `textures.minecraft.net`).
- `crab.legacyfix.textures`: Converts modern `64x64` skins (including outer jacket/sleeve/pants layers and `Slim` 3px arms) to legacy `64x32` format and normalizes HD capes (`SkinConverter`, `LegacyTextureURLConnection`).
- `crab.legacyfix.cache`: In-memory + local disk texture cache (`TextureCache`) with TTL and negative caching for missing profiles.

## Building

Requires a JDK (Java 8 or newer; bytecode targets Java 8 for compatibility with legacy Minecraft runtimes):

```bash
cd legacy-fix
./gradlew clean build
```

The resulting agent JAR is generated at:

```text
legacy-fix/build/libs/crab-legacy-fix.jar
```

Crab Launcher's build and packaging scripts bundle `crab-legacy-fix.jar` automatically so end users never need to compile or install it manually.
