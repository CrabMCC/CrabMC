package crab.legacyfix.textures;

import java.awt.AlphaComposite;
import java.awt.Graphics2D;
import java.awt.RenderingHints;
import java.awt.image.BufferedImage;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import javax.imageio.ImageIO;

/**
 * Converts modern Minecraft 64x64 skins (including Slim/Alex arms and outer layers)
 * into legacy 64x32 format compatible with Alpha, Beta, and Release 1.0 - 1.7.5 clients.
 * Also normalizes cape textures to 64x32 when needed.
 */
public final class SkinConverter {
    private SkinConverter() {}

    public static byte[] convertSkinForLegacy(byte[] pngBytes, boolean slimModel, boolean convertTo64x32) {
        if (pngBytes == null || pngBytes.length == 0) {
            return null;
        }
        if (!convertTo64x32) {
            return pngBytes;
        }
        try {
            BufferedImage src = ImageIO.read(new ByteArrayInputStream(pngBytes));
            if (src == null) {
                return null;
            }
            int w = src.getWidth();
            int h = src.getHeight();
            if (w == 64 && h == 32) {
                return pngBytes;
            }
            if (w != 64 || h != 64) {
                return pngBytes;
            }

            BufferedImage dst = new BufferedImage(64, 32, BufferedImage.TYPE_INT_ARGB);
            Graphics2D g = dst.createGraphics();
            try {
                // 1. Copy base upper half (head, hat, torso, right leg, right arm)
                g.setComposite(AlphaComposite.Src);
                g.drawImage(src, 0, 0, 64, 32, 0, 0, 64, 32, null);

                // 2. Composite modern 64x64 outer layers onto the base torso/leg/arm regions
                //    so jacket, pants, and sleeves remain visible in legacy Minecraft.
                g.setComposite(AlphaComposite.SrcOver);
                // Right pants (0, 32, 16x16) -> Right leg (0, 16)
                g.drawImage(src, 0, 16, 16, 32, 0, 32, 16, 48, null);
                // Jacket (16, 32, 24x16) -> Body (16, 16)
                g.drawImage(src, 16, 16, 40, 32, 16, 32, 40, 48, null);
                // Right sleeve (40, 32, 16x16) -> Right arm (40, 16)
                g.drawImage(src, 40, 16, 56, 32, 40, 32, 56, 48, null);

                // 3. If Slim (3px arms), expand the arm box from 3px to 4px so legacy 4px arms
                //    do not display empty/black strips along the outer edge.
                if (slimModel) {
                    expandSlimArmToClassic(dst);
                }
            } finally {
                g.dispose();
            }

            ByteArrayOutputStream out = new ByteArrayOutputStream();
            ImageIO.write(dst, "PNG", out);
            return out.toByteArray();
        } catch (IOException ignored) {
            return null;
        }
    }

    public static byte[] normalizeCapeForLegacy(byte[] pngBytes) {
        if (pngBytes == null || pngBytes.length == 0) {
            return null;
        }
        try {
            BufferedImage src = ImageIO.read(new ByteArrayInputStream(pngBytes));
            if (src == null) {
                return null;
            }
            if (src.getWidth() == 64 && src.getHeight() == 32) {
                return pngBytes;
            }
            // Downscale HD capes (e.g. 128x64) with nearest-neighbor so legacy ImageBufferDownload accepts them
            BufferedImage dst = new BufferedImage(64, 32, BufferedImage.TYPE_INT_ARGB);
            Graphics2D g = dst.createGraphics();
            try {
                g.setRenderingHint(RenderingHints.KEY_INTERPOLATION, RenderingHints.VALUE_INTERPOLATION_NEAREST_NEIGHBOR);
                g.setComposite(AlphaComposite.Src);
                g.drawImage(src, 0, 0, 64, 32, null);
            } finally {
                g.dispose();
            }
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            ImageIO.write(dst, "PNG", out);
            return out.toByteArray();
        } catch (IOException ignored) {
            return null;
        }
    }

    private static void expandSlimArmToClassic(BufferedImage img) {
        // Slim arm UV at (40, 16) has:
        //   Top: (44, 16, 3x4) -> classic (44, 16, 4x4)
        //   Bottom: (47, 16, 3x4) -> classic (48, 16, 4x4)
        //   Front: (44, 20, 3x12) -> classic (44, 20, 4x12)
        //   Left: (47, 20, 4x12) -> classic (48, 20, 4x12)
        //   Back: (51, 20, 3x12) -> classic (52, 20, 4x12)
        BufferedImage copy = new BufferedImage(16, 16, BufferedImage.TYPE_INT_ARGB);
        for (int y = 0; y < 16; y++) {
            for (int x = 0; x < 16; x++) {
                copy.setRGB(x, y, img.getRGB(40 + x, 16 + y));
            }
        }
        // Clear arm area
        for (int y = 16; y < 32; y++) {
            for (int x = 44; x < 56; x++) {
                img.setRGB(x, y, 0);
            }
        }
        // Top (3 -> 4)
        for (int y = 0; y < 4; y++) {
            img.setRGB(44, 16 + y, copy.getRGB(4, y));
            img.setRGB(45, 16 + y, copy.getRGB(5, y));
            img.setRGB(46, 16 + y, copy.getRGB(5, y));
            img.setRGB(47, 16 + y, copy.getRGB(6, y));
        }
        // Bottom (3 -> 4)
        for (int y = 0; y < 4; y++) {
            img.setRGB(48, 16 + y, copy.getRGB(7, y));
            img.setRGB(49, 16 + y, copy.getRGB(8, y));
            img.setRGB(50, 16 + y, copy.getRGB(8, y));
            img.setRGB(51, 16 + y, copy.getRGB(9, y));
        }
        // Front (3 -> 4), Left (4 -> 4 shifted +1), Back (3 -> 4 shifted +1)
        for (int y = 4; y < 16; y++) {
            // Front
            img.setRGB(44, 16 + y, copy.getRGB(4, y));
            img.setRGB(45, 16 + y, copy.getRGB(5, y));
            img.setRGB(46, 16 + y, copy.getRGB(5, y));
            img.setRGB(47, 16 + y, copy.getRGB(6, y));
            // Left (4px)
            for (int x = 0; x < 4; x++) {
                img.setRGB(48 + x, 16 + y, copy.getRGB(7 + x, y));
            }
            // Back (3 -> 4)
            img.setRGB(52, 16 + y, copy.getRGB(11, y));
            img.setRGB(53, 16 + y, copy.getRGB(12, y));
            img.setRGB(54, 16 + y, copy.getRGB(12, y));
            img.setRGB(55, 16 + y, copy.getRGB(13, y));
        }
    }
}
