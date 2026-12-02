package crab.legacyfix;

import crab.legacyfix.cache.TextureCache;
import crab.legacyfix.compatibility.AlphaCompatibilityAdapter;
import crab.legacyfix.compatibility.LegacyUrlMatcher;
import crab.legacyfix.compatibility.LegacyUrlMatcher.TextureKind;
import crab.legacyfix.compatibility.LegacyVersionProfile;
import crab.legacyfix.services.MojangProfileService;
import crab.legacyfix.textures.SkinConverter;

import java.awt.Color;
import java.awt.Graphics2D;
import java.awt.image.BufferedImage;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import javax.imageio.ImageIO;

/**
 * Self-contained verification suite for Crab Legacy Fix (Alpha, Beta, and legacy Releases).
 */
public final class LegacyFixTests {
    public static void main(String[] args) throws Exception {
        testVersionDetection();
        testLegacyUrlMatching();
        testAlphaCompatibilityAdapter();
        testSkinConversion64x64To64x32();
        testMojangTexturesParsing();
        testTextureCache();
        System.out.println("All Crab Legacy Fix tests passed!");
    }

    private static void testVersionDetection() {
        assertTrue(LegacyVersionProfile.detect("a1.2.6").isLegacySupported(), "Alpha should be supported");
        assertTrue(LegacyVersionProfile.detect("b1.7.3").isLegacySupported(), "Beta should be supported");
        assertTrue(LegacyVersionProfile.detect("1.2.5").isLegacySupported(), "1.2.5 should be supported");
        assertTrue(LegacyVersionProfile.detect("1.5.2").isLegacySupported(), "1.5.2 should be supported");
        assertTrue(LegacyVersionProfile.detect("1.6.4").isLegacySupported(), "1.6.4 should be supported");
        assertTrue(LegacyVersionProfile.detect("1.7.5").isLegacySupported(), "1.7.5 should be supported");
        assertTrue(!LegacyVersionProfile.detect("1.7.10").isLegacySupported(), "1.7.10 should be modern");
        assertTrue(!LegacyVersionProfile.detect("1.21.4").isLegacySupported(), "1.21.4 should be modern");
    }

    private static void testLegacyUrlMatching() throws Exception {
        LegacyUrlMatcher.Match m1 = LegacyUrlMatcher.match(new URL("http://www.minecraft.net/skin/Notch.png"));
        assertTrue(m1 != null && m1.getKind() == TextureKind.SKIN && "Notch".equals(m1.getUsername()), "Alpha skin URL");

        LegacyUrlMatcher.Match m2 = LegacyUrlMatcher.match(new URL("http://www.minecraft.net/cloak/get.jsp?user=jeb_"));
        assertTrue(m2 != null && m2.getKind() == TextureKind.CAPE && "jeb_".equals(m2.getUsername()), "Alpha cape URL");

        LegacyUrlMatcher.Match m3 = LegacyUrlMatcher.match(new URL("http://s3.amazonaws.com/MinecraftSkins/Steve.png"));
        assertTrue(m3 != null && m3.getKind() == TextureKind.SKIN && "Steve".equals(m3.getUsername()), "S3 skin URL");

        LegacyUrlMatcher.Match m4 = LegacyUrlMatcher.match(new URL("http://s3.amazonaws.com/MinecraftCloaks/Steve.png"));
        assertTrue(m4 != null && m4.getKind() == TextureKind.CAPE && "Steve".equals(m4.getUsername()), "S3 cape URL");

        LegacyUrlMatcher.Match m5 = LegacyUrlMatcher.match(new URL("http://skins.minecraft.net/MinecraftSkins/Alex.png"));
        assertTrue(m5 != null && m5.getKind() == TextureKind.SKIN && "Alex".equals(m5.getUsername()), "1.6-1.7.5 skin URL");

        LegacyUrlMatcher.Match m6 = LegacyUrlMatcher.match(new URL("https://sessionserver.mojang.com/session/minecraft/profile/abc"));
        assertTrue(m6 == null, "Modern Mojang API must never be intercepted");
    }

    private static void testAlphaCompatibilityAdapter() throws Exception {
        AlphaCompatibilityAdapter adapter = new AlphaCompatibilityAdapter("RealPlayer");
        LegacyVersionProfile alpha = LegacyVersionProfile.detect("a1.2.6");
        LegacyVersionProfile beta = LegacyVersionProfile.detect("b1.8.1");

        assertTrue(AlphaCompatibilityAdapter.isAlphaPlaceholderUsername("Player524"), "Player524 is Alpha placeholder");
        assertTrue(AlphaCompatibilityAdapter.isAlphaPlaceholderUsername("Player"), "Player is Alpha placeholder");
        assertTrue(!AlphaCompatibilityAdapter.isAlphaPlaceholderUsername("Notch"), "Notch is not placeholder");

        assertTrue("RealPlayer".equals(adapter.resolveEffectiveUsername(alpha, "Player524")),
                "Alpha placeholder remaps to configured username");
        assertTrue("OtherUser".equals(adapter.resolveEffectiveUsername(alpha, "OtherUser")),
                "Non-placeholder Alpha username is preserved");
        assertTrue("Notch".equals(adapter.resolveEffectiveUsername(beta, "Notch")),
                "Beta username is preserved");

        LegacyUrlMatcher.Match aSkin = AlphaCompatibilityAdapter.matchAlphaUrl(
                new URL("http://minecraft.net/skin/Player524.png"));
        assertTrue(aSkin != null && aSkin.getKind() == TextureKind.SKIN && "Player524".equals(aSkin.getUsername()),
                "Alpha skin URL without www");

        LegacyUrlMatcher.Match aCape = AlphaCompatibilityAdapter.matchAlphaUrl(
                new URL("http://www.minecraft.net/cloak/get.jsp?user=Player524"));
        assertTrue(aCape != null && aCape.getKind() == TextureKind.CAPE && "Player524".equals(aCape.getUsername()),
                "Alpha cloak URL");
    }

    private static void testSkinConversion64x64To64x32() throws Exception {
        BufferedImage modern = new BufferedImage(64, 64, BufferedImage.TYPE_INT_ARGB);
        Graphics2D g = modern.createGraphics();
        g.setColor(new Color(40, 120, 200, 255));
        g.fillRect(0, 0, 64, 32);
        // Paint jacket overlay pixel on lower half (20, 36) -> should composite to (20, 20)
        g.setColor(new Color(255, 117, 31, 255));
        g.fillRect(20, 36, 4, 4);
        g.dispose();

        ByteArrayOutputStream baos = new ByteArrayOutputStream();
        ImageIO.write(modern, "PNG", baos);
        byte[] converted = SkinConverter.convertSkinForLegacy(baos.toByteArray(), true, true);
        assertTrue(converted != null && converted.length > 0, "Converted PNG must not be empty");

        BufferedImage out = ImageIO.read(new ByteArrayInputStream(converted));
        assertTrue(out.getWidth() == 64 && out.getHeight() == 32, "Converted skin must be 64x32");
        assertTrue((out.getRGB(20, 20) & 0xFFFFFF) == 0xFF751F, "Jacket overlay must composite onto body");
    }

    private static void testMojangTexturesParsing() {
        String sample = "{\"textures\":{\"SKIN\":{\"url\":\"http://textures.minecraft.net/texture/abc123\",\"metadata\":{\"model\":\"slim\"}},\"CAPE\":{\"url\":\"http://textures.minecraft.net/texture/cape999\"}}}";
        MojangProfileService.ResolvedTextures parsed = MojangProfileService.parseTexturesPayload(sample);
        assertTrue(parsed != null, "Parsed textures should not be null");
        assertTrue("https://textures.minecraft.net/texture/abc123".equals(parsed.skinUrl), "Skin URL normalized to HTTPS");
        assertTrue(parsed.slimModel, "Slim model detected");
        assertTrue("https://textures.minecraft.net/texture/cape999".equals(parsed.capeUrl), "Cape URL normalized to HTTPS");

        byte[] decoded = MojangProfileService.decodeBase64("SGVsbG8=");
        assertTrue(decoded != null && "Hello".equals(new String(decoded, StandardCharsets.UTF_8)), "Base64 decode");
    }

    private static void testTextureCache() {
        File tmpDir = new File(System.getProperty("java.io.tmpdir"), "crab-legacyfix-test-" + System.nanoTime());
        TextureCache cache = new TextureCache(tmpDir);
        assertTrue(!cache.get(TextureKind.SKIN, "TestPlayer").hit, "Initial cache miss");
        cache.put(TextureKind.SKIN, "TestPlayer", new byte[] {1, 2, 3, 4});
        TextureCache.LookupResult res = cache.get(TextureKind.SKIN, "TestPlayer");
        assertTrue(res.hit && res.bytes != null && res.bytes.length == 4, "Cache hit after put");
        cache.put(TextureKind.CAPE, "NoCapePlayer", null);
        TextureCache.LookupResult neg = cache.get(TextureKind.CAPE, "NoCapePlayer");
        assertTrue(neg.hit && neg.bytes == null, "Negative cache hit");
    }

    private static void assertTrue(boolean cond, String message) {
        if (!cond) {
            throw new AssertionError("Test failed: " + message);
        }
    }
}
