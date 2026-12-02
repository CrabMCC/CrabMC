package crab.localskins.textures;

import java.awt.AlphaComposite;
import java.awt.Graphics2D;
import java.awt.RenderingHints;
import java.awt.image.BufferedImage;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import javax.imageio.ImageIO;

/**
 * Processes local skin and cape PNG textures for both legacy (64x32) and modern (64x64) Minecraft clients.
 */
public final class LocalSkinProcessor {
    private LocalSkinProcessor() {}

    public static byte[] prepareSkinBytes(byte[] rawPng, boolean slimModel, boolean convertTo64x32) {
        if (rawPng == null || rawPng.length == 0) {
            return null;
        }
        if (!convertTo64x32) {
            return rawPng;
        }
        try {
            BufferedImage src = ImageIO.read(new ByteArrayInputStream(rawPng));
            if (src == null) {
                return null;
            }
            if (src.getWidth() == 64 && src.getHeight() == 32) {
                return rawPng;
            }
            if (src.getWidth() != 64 || src.getHeight() != 64) {
                return rawPng;
            }

            BufferedImage dst = new BufferedImage(64, 32, BufferedImage.TYPE_INT_ARGB);
            Graphics2D g = dst.createGraphics();
            try {
                g.setComposite(AlphaComposite.Src);
                g.drawImage(src, 0, 0, 64, 32, 0, 0, 64, 32, null);

                // Composite modern outer layers onto legacy base torso/leg/arm
                g.setComposite(AlphaComposite.SrcOver);
                g.drawImage(src, 0, 16, 16, 32, 0, 32, 16, 48, null);
                g.drawImage(src, 16, 16, 40, 32, 16, 32, 40, 48, null);
                g.drawImage(src, 40, 16, 56, 32, 40, 32, 56, 48, null);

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

    public static byte[] prepareCapeBytes(byte[] rawPng, boolean normalizeTo64x32) {
        if (rawPng == null || rawPng.length == 0) {
            return null;
        }
        if (!normalizeTo64x32) {
            return rawPng;
        }
        try {
            BufferedImage src = ImageIO.read(new ByteArrayInputStream(rawPng));
            if (src == null) {
                return null;
            }
            if (src.getWidth() == 64 && src.getHeight() == 32) {
                return rawPng;
            }
            BufferedImage dst = new BufferedImage(64, 32, BufferedImage.TYPE_INT_ARGB);
            Graphics2D g = dst.createGraphics();
            try {
                g.setRenderingHint(
                        RenderingHints.KEY_INTERPOLATION,
                        RenderingHints.VALUE_INTERPOLATION_NEAREST_NEIGHBOR);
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
        BufferedImage copy = new BufferedImage(16, 16, BufferedImage.TYPE_INT_ARGB);
        for (int y = 0; y < 16; y++) {
            for (int x = 0; x < 16; x++) {
                copy.setRGB(x, y, img.getRGB(40 + x, 16 + y));
            }
        }
        for (int y = 16; y < 32; y++) {
            for (int x = 44; x < 56; x++) {
                img.setRGB(x, y, 0);
            }
        }
        for (int y = 0; y < 4; y++) {
            img.setRGB(44, 16 + y, copy.getRGB(4, y));
            img.setRGB(45, 16 + y, copy.getRGB(5, y));
            img.setRGB(46, 16 + y, copy.getRGB(5, y));
            img.setRGB(47, 16 + y, copy.getRGB(6, y));

            img.setRGB(48, 16 + y, copy.getRGB(7, y));
            img.setRGB(49, 16 + y, copy.getRGB(8, y));
            img.setRGB(50, 16 + y, copy.getRGB(8, y));
            img.setRGB(51, 16 + y, copy.getRGB(9, y));
        }
        for (int y = 4; y < 16; y++) {
            img.setRGB(44, 16 + y, copy.getRGB(4, y));
            img.setRGB(45, 16 + y, copy.getRGB(5, y));
            img.setRGB(46, 16 + y, copy.getRGB(5, y));
            img.setRGB(47, 16 + y, copy.getRGB(6, y));
            for (int x = 0; x < 4; x++) {
                img.setRGB(48 + x, 16 + y, copy.getRGB(7 + x, y));
            }
            img.setRGB(52, 16 + y, copy.getRGB(11, y));
            img.setRGB(53, 16 + y, copy.getRGB(12, y));
            img.setRGB(54, 16 + y, copy.getRGB(12, y));
            img.setRGB(55, 16 + y, copy.getRGB(13, y));
        }
    }
}
