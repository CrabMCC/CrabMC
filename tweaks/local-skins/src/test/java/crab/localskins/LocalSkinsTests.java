package crab.localskins;

import com.mojang.authlib.GameProfile;
import com.mojang.authlib.properties.Property;
import com.mojang.authlib.yggdrasil.YggdrasilMinecraftSessionService;
import crab.localskins.compatibility.LegacyHttpAdapter;
import crab.localskins.compatibility.ModernSessionAdapter;
import crab.localskins.compatibility.VersionEra;
import crab.localskins.textures.LocalSkinProcessor;
import crab.localskins.textures.LocalTextureStore;

import java.awt.Color;
import java.awt.Graphics2D;
import java.awt.image.BufferedImage;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.KeyFactory;
import java.security.PublicKey;
import java.security.Signature;
import java.security.spec.X509EncodedKeySpec;
import java.util.Base64;
import java.util.UUID;
import javax.imageio.ImageIO;

/**
 * Self-contained verification suite for Crab Local Skins across Alpha, Beta, 1.7.10, 1.21.x, and 26.3.
 */
public final class LocalSkinsTests {
    public static void main(String[] args) throws Exception {
        testVersionEras();
        testLegacyAndAlphaMatching();
        testModernSessionMatchingAndCrypto();
        testSkinConversion();
        if ("true".equalsIgnoreCase(System.getProperty("crab.localskins.testAgentRuntime"))) {
            testAgentRuntimeOnModern26_3();
        }
        System.out.println("All Crab Local Skins tests passed!");
    }

    private static void testVersionEras() {
        assertTrue(VersionEra.detect("a1.2.6").getKind() == VersionEra.Kind.ALPHA, "Alpha era");
        assertTrue(VersionEra.detect("b1.8.1").getKind() == VersionEra.Kind.BETA, "Beta era");
        assertTrue(VersionEra.detect("1.5.2").getKind() == VersionEra.Kind.RELEASE_LEGACY, "1.5.2 legacy");
        assertTrue(VersionEra.detect("1.7.10").getKind() == VersionEra.Kind.RELEASE_1_7_MODERN, "1.7.10 hybrid");
        assertTrue(VersionEra.detect("1.21.4").getKind() == VersionEra.Kind.MODERN, "1.21.4 modern");
        assertTrue(VersionEra.detect("26.3").getKind() == VersionEra.Kind.MODERN, "26.3 modern");
        assertTrue(!VersionEra.detect("26.3").requiresLegacy64x32Skin(), "26.3 preserves 64x64");
        assertTrue(VersionEra.detect("26.3").usesModernSessionServer(), "26.3 uses modern sessionserver");
        assertTrue(VersionEra.detect("1.7.10").requiresLegacy64x32Skin(), "1.7.10 requires 64x32");
    }

    private static void testLegacyAndAlphaMatching() throws Exception {
        LocalTextureStore store = new LocalTextureStore(
                "OfflineHero", "00112233445566778899aabbccddeeff", false, new byte[] {1, 2}, new byte[] {3, 4});
        VersionEra alpha = VersionEra.detect("a1.2.6");
        VersionEra beta = VersionEra.detect("b1.8.1");

        assertTrue(
                LegacyHttpAdapter.match(new URL("http://www.minecraft.net/skin/Player524.png"), alpha, store)
                        == LegacyHttpAdapter.ResponseKind.SKIN,
                "Alpha placeholder matches offline player");
        assertTrue(
                LegacyHttpAdapter.match(new URL("http://s3.amazonaws.com/MinecraftSkins/OfflineHero.png"), beta, store)
                        == LegacyHttpAdapter.ResponseKind.SKIN,
                "Beta skin matches offline player");
        assertTrue(
                LegacyHttpAdapter.match(new URL("http://s3.amazonaws.com/MinecraftCloaks/OfflineHero.png"), beta, store)
                        == LegacyHttpAdapter.ResponseKind.CAPE,
                "Beta cape matches offline player");
        assertTrue(
                LegacyHttpAdapter.match(new URL("http://s3.amazonaws.com/MinecraftSkins/SomeoneElse.png"), beta, store)
                        == null,
                "Other player usernames are not intercepted");
    }

    private static void testModernSessionMatchingAndCrypto() throws Exception {
        String uuid = "00112233445566778899aabbccddeeff";
        LocalTextureStore store = new LocalTextureStore(
                "OfflineHero", uuid, true, new byte[] {1, 2, 3, 4}, new byte[] {5, 6, 7, 8});

        assertTrue(
                ModernSessionAdapter.match(
                        new URL("https://sessionserver.mojang.com/session/minecraft/profile/" + uuid + "?unsigned=false"),
                        store) == ModernSessionAdapter.MatchKind.PROFILE_JSON,
                "Modern sessionserver profile match");
        assertTrue(
                ModernSessionAdapter.match(
                        new URL("https://api.minecraftservices.com/publickeys"),
                        store) == ModernSessionAdapter.MatchKind.PUBLIC_KEYS_JSON,
                "Modern publickeys endpoint match");
        assertTrue(
                ModernSessionAdapter.match(
                        new URL("https://api.mojang.com/users/profiles/minecraft/OfflineHero"),
                        store) == ModernSessionAdapter.MatchKind.USERNAME_LOOKUP_JSON,
                "Modern username lookup match");
        assertTrue(
                ModernSessionAdapter.match(
                        new URL("https://api.minecraftservices.com/minecraft/profile/lookup/name/OfflineHero"),
                        store) == ModernSessionAdapter.MatchKind.USERNAME_LOOKUP_JSON,
                "MinecraftServices username lookup match");
        assertTrue(
                ModernSessionAdapter.match(
                        new URL("https://textures.minecraft.net/texture/" + store.getSkinHash()),
                        store) == ModernSessionAdapter.MatchKind.SKIN_PNG,
                "Modern content-hashed skin URL match");
        assertTrue(
                ModernSessionAdapter.match(
                        new URL("https://textures.minecraft.net/texture/" + store.getCapeHash()),
                        store) == ModernSessionAdapter.MatchKind.CAPE_PNG,
                "Modern content-hashed cape URL match");

        String profileJson = new String(ModernSessionAdapter.buildProfileJson(store), StandardCharsets.UTF_8);
        assertTrue(profileJson.contains("\"name\":\"textures\""), "Profile JSON contains textures property");
        assertTrue(profileJson.contains("\"signature\":\""), "Profile JSON contains RSA signature");
        assertTrue(profileJson.contains(uuid), "Profile JSON contains offline UUID");

        // Extract value & signature and verify cryptographically against /publickeys JSON!
        String valueB64 = extractJsonField(profileJson, "value");
        String sigB64 = extractJsonField(profileJson, "signature");
        String keysJson = new String(ModernSessionAdapter.buildPublicKeysJson(), StandardCharsets.UTF_8);
        String pubKeyB64 = extractJsonField(keysJson, "publicKey");

        byte[] keyBytes = Base64.getDecoder().decode(pubKeyB64);
        PublicKey pubKey = KeyFactory.getInstance("RSA").generatePublic(new X509EncodedKeySpec(keyBytes));
        Signature verifier = Signature.getInstance("SHA1withRSA");
        verifier.initVerify(pubKey);
        verifier.update(valueB64.getBytes(StandardCharsets.UTF_8));
        assertTrue(verifier.verify(Base64.getDecoder().decode(sigB64)),
                "RSA SHA1withRSA signature verifies against publickeys JSON");

        String decodedTextures = new String(Base64.getDecoder().decode(valueB64), StandardCharsets.UTF_8);
        assertTrue(decodedTextures.contains(store.getSkinHash()), "Textures JSON references content-hashed skin URL");
        assertTrue(decodedTextures.contains(store.getCapeHash()), "Textures JSON references content-hashed cape URL");
        assertTrue(decodedTextures.contains("\"model\":\"slim\""), "Textures JSON includes slim metadata");
    }

    private static void testAgentRuntimeOnModern26_3() throws Exception {
        // 1. Verify Authlib bytecode patching on YggdrasilMinecraftSessionService.getPackedTextures & Property.isSignatureValid
        YggdrasilMinecraftSessionService sessionService = new YggdrasilMinecraftSessionService();
        GameProfile offlineProfile = new GameProfile(
                UUID.fromString("00112233-4455-6677-8899-aabbccddeeff"), "OfflineHero");
        Property injected = sessionService.getPackedTextures(offlineProfile);
        assertTrue(injected != null, "Patched getPackedTextures must return local Property for offline player");
        assertTrue("textures".equals(injected.name()), "Property name is textures");
        assertTrue(injected.signature() != null && !injected.signature().isEmpty(), "Property has signature");
        assertTrue(injected.isSignatureValid(null), "Patched Property.isSignatureValid returns true for our signed property");

        // Unrelated player must NOT be intercepted
        GameProfile otherProfile = new GameProfile(UUID.randomUUID(), "OtherPlayer");
        assertTrue(sessionService.getPackedTextures(otherProfile) == null, "Other player must not be intercepted");
        Property foreignProp = new Property("textures", "abc", "foreign-sig");
        assertTrue(!foreignProp.isSignatureValid(null), "Foreign property signature must not be accepted");

        // 2. Verify URLStreamHandlerFactory works cleanly on modern Java (no InaccessibleObjectException)
        String keysBody = readUrl(new URL("https://api.minecraftservices.com/publickeys"));
        assertTrue(keysBody.contains("profilePropertyKeys"), "Intercepted /publickeys returns profilePropertyKeys");

        String profileBody = readUrl(new URL(
                "https://sessionserver.mojang.com/session/minecraft/profile/00112233445566778899aabbccddeeff?unsigned=false"));
        assertTrue(profileBody.contains("\"signature\":\""), "Intercepted sessionserver profile returns signed JSON");
    }

    private static String readUrl(URL url) throws Exception {
        InputStream in = url.openStream();
        try {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[4096];
            int n;
            while ((n = in.read(buf)) != -1) {
                out.write(buf, 0, n);
            }
            return new String(out.toByteArray(), StandardCharsets.UTF_8);
        } finally {
            in.close();
        }
    }

    private static String extractJsonField(String json, String field) {
        String needle = "\"" + field + "\":\"";
        int start = json.indexOf(needle);
        assertTrue(start >= 0, "Missing JSON field " + field);
        start += needle.length();
        int end = json.indexOf('"', start);
        assertTrue(end > start, "Unterminated JSON field " + field);
        return json.substring(start, end);
    }

    private static void testSkinConversion() throws Exception {
        BufferedImage modern = new BufferedImage(64, 64, BufferedImage.TYPE_INT_ARGB);
        Graphics2D g = modern.createGraphics();
        g.setColor(new Color(20, 90, 180, 255));
        g.fillRect(0, 0, 64, 32);
        g.dispose();
        ByteArrayOutputStream baos = new ByteArrayOutputStream();
        ImageIO.write(modern, "PNG", baos);

        byte[] legacyBytes = LocalSkinProcessor.prepareSkinBytes(baos.toByteArray(), true, true);
        BufferedImage legacyImg = ImageIO.read(new ByteArrayInputStream(legacyBytes));
        assertTrue(legacyImg.getWidth() == 64 && legacyImg.getHeight() == 32, "Converted to 64x32");

        byte[] modernBytes = LocalSkinProcessor.prepareSkinBytes(baos.toByteArray(), true, false);
        BufferedImage modernImg = ImageIO.read(new ByteArrayInputStream(modernBytes));
        assertTrue(modernImg.getWidth() == 64 && modernImg.getHeight() == 64, "Preserved 64x64 for modern");
    }

    private static void assertTrue(boolean cond, String msg) {
        if (!cond) {
            throw new AssertionError("Test failed: " + msg);
        }
    }
}
