# Crab Local Skins

**Crab Local Skins** is Crab Launcher's client-side Java Agent for applying custom local skins (Classic and Slim) and capes to **offline accounts** without internet access, external skin servers, or permanently modifying Minecraft JAR files.

## Supported Versions & Modloaders

| Era | Versions | Mechanism |
|---|---|---|
| **Alpha** | `a1.0.x` – `a1.2.6` | Intercepts `www.minecraft.net/skin/...` (including Alpha `Player###` placeholders) and converts skins to `64x32` |
| **Beta** | `b1.0` – `b1.8.1` | Intercepts `s3.amazonaws.com/MinecraftSkins` & `MinecraftCloaks` and converts skins to `64x32` |
| **Early Releases** | `1.0` – `1.7.5` | Intercepts `s3.amazonaws.com` & `skins.minecraft.net` skin/cape endpoints (`64x32`) |
| **1.7.6 – 1.7.10** | `1.7.6` – `1.7.10` | Intercepts `sessionserver.mojang.com` profile & `textures.minecraft.net` synthetic URLs (`64x32`) |
| **Modern Releases** | `1.8` – `1.21+` | Intercepts `sessionserver.mojang.com` profile & `textures.minecraft.net` synthetic URLs (`64x64` / `64x32`, Classic & Slim) |

Because interception runs at the JVM `java.net.URL` layer via `-javaagent`, it works transparently across **Vanilla, Fabric, Forge, and NeoForge** without conflicting with Mixin, ASM, or ModLauncher.

## Activation Rules

- Activated **only** for **offline accounts** that have a custom local skin configured in Crab Launcher.
- **Never** loaded for Microsoft accounts.
- Never interferes with Microsoft authentication or Crab Legacy Fix.

## Building

```bash
cd tweaks/local-skins
./gradlew clean build
```

The compiled agent JAR is copied automatically to `assets/tweaks/local-skins/crab-local-skins.jar`.
